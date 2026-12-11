//! Size limits enforced while streaming, quotas and the per-tenant rate.

use crate::support::fixture::{World, create_cache, owner_key, token, wait_until};
use crate::support::frames::{self, Entry};
use crate::support::http::{connect, head_text, read_response, request};
use crate::support::server::{Client, Options};
use oxabl_cache_format as format;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn a_body_over_the_limit_is_refused_with_413_while_it_is_still_streaming() {
    let world = World::start("body-limits", Options::default());
    let mut stream = connect(&world.server.public);
    let headers = [
        ("Authorization", format!("Bearer {}", world.ci.token)),
        ("Content-Type", "application/json".to_owned()),
        ("Transfer-Encoding", "chunked".to_owned()),
    ];
    stream
        .write_all(head_text("POST", &world.path("/uploads"), &headers).as_bytes())
        .expect("head");
    let chunk = vec![b'a'; 64 * 1024];
    for _ in 0..17 {
        let framed = [format!("{:x}\r\n", chunk.len()).as_bytes(), &chunk, b"\r\n"].concat();
        if stream.write_all(&framed).is_err() {
            break;
        }
    }
    let refused = read_response(&mut stream);
    assert_eq!(
        refused.status, 413,
        "the response arrives before the body ends"
    );
    assert_eq!(refused.error_code(), "too_large");

    let declared = request(
        &world.server.public,
        "POST",
        &world.path("/lookup"),
        &[
            ("Authorization", format!("Bearer {}", world.ci.token)),
            ("Content-Type", "application/vnd.oxabl-cache.v1".to_owned()),
        ],
        &vec![0u8; 400_000],
    );
    assert_eq!(
        declared.status, 413,
        "a lookup frame has a size bound of its own"
    );
    let ids = vec![frames::lookup_id(); 10_001];
    let (oversized, _) = frames::lookup(&ids[..10_000], true, false, true, false);
    let mut one_more = oversized.clone();
    one_more.extend_from_slice(&ids[10_000]);
    assert_eq!(
        world
            .ci
            .binary("POST", &world.path("/lookup"), &one_more)
            .status,
        413,
        "10,001 ids do not fit the frame's size bound"
    );
    let too_many = {
        let mut frame = oversized;
        frame[8..12].copy_from_slice(&10_001u32.to_be_bytes());
        world.ci.binary("POST", &world.path("/lookup"), &frame)
    };
    assert_eq!(
        too_many.status, 400,
        "more than 10,000 ids is a malformed frame"
    );
}

#[test]
fn uploads_over_the_hard_quota_or_the_pack_limit_are_refused() {
    let world = World::build(
        "quota",
        Options::default(),
        json!({}),
        json!({"hard_bytes": 1_048_576}),
    );
    let reserved = world.reserve(&world.ci, "trusted", 2_000_000);
    assert_eq!(reserved.status, 200);
    assert_eq!(reserved.json()["packs"][0]["status"], "quota_exceeded");
    let fits = world.reserve(&world.ci, "trusted", 500_000);
    assert_eq!(fits.json()["packs"][0]["status"], "ok");
    let too_big = world.reserve(&world.ci, "trusted", 34 * 1024 * 1024);
    assert_eq!(
        (too_big.status, too_big.error_code().as_str()),
        (413, "too_large")
    );
    assert_eq!(world.info(&world.ci)["quota"]["pending_bytes"], 500_000);

    let pack = frames::pack(world.cache_bytes, &[400_000]);
    let (_, statuses) = world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &pack,
        &[Entry::new(frames::lookup_id(), 0)],
    );
    assert_eq!(statuses, vec![format::CommitStatus::Committed]);
}

#[test]
fn concurrent_reservations_never_admit_more_than_the_hard_quota() {
    let world = World::build(
        "quota-race",
        Options::default(),
        json!({}),
        json!({"hard_bytes": 1_048_576}),
    );
    let statuses: Vec<String> = std::thread::scope(|scope| {
        let attempts: Vec<_> = (0..24)
            .map(|_| scope.spawn(|| world.reserve(&world.ci, "trusted", 300_000)))
            .collect();
        attempts
            .into_iter()
            .map(|attempt| {
                let answer = attempt.join().expect("reservation");
                assert_eq!(answer.status, 200);
                answer.json()["packs"][0]["status"]
                    .as_str()
                    .expect("status")
                    .to_owned()
            })
            .collect()
    });
    let admitted = statuses.iter().filter(|status| *status == "ok").count();
    assert_eq!(
        admitted, 3,
        "three packs of 300,000 fit a quota of 1,048,576: {statuses:?}"
    );
    assert!(
        statuses
            .iter()
            .all(|status| status == "ok" || status == "quota_exceeded"),
        "{statuses:?}"
    );
    assert_eq!(world.info(&world.ci)["quota"]["pending_bytes"], 900_000);
}

#[test]
fn api_routes_are_rate_limited_per_tenant_and_object_routes_are_not() {
    let world = World::build(
        "rate-limit",
        Options {
            frozen_clock: true,
            url_lifetime: "300s",
            grace: "400s",
            ..Options::default()
        },
        json!({"rate": 1, "burst": 60}),
        json!({}),
    );
    let pack = frames::pack(world.cache_bytes, &[3_000]);
    let key = frames::lookup_id();
    world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &pack,
        &[Entry::new(key, 0)],
    );
    let (bytes, shape) = world.fetch(&world.reader, &[key]);
    let url = format::LookupResponse::decode(&bytes, &shape)
        .expect("OXLR")
        .packs[0]
        .url
        .to_owned();

    let mut limited = None;
    for _ in 0..200 {
        let answer = world.reader.json("GET", &world.path(""), None);
        if answer.status == 429 {
            limited = Some(answer);
            break;
        }
    }
    let limited = limited.expect("the burst runs out");
    assert_eq!(limited.error_code(), "rate_limited");
    assert!(limited.header("retry-after").is_some());
    assert_eq!(limited.json()["error"]["retryable"], true);
    for _ in 0..30 {
        assert_eq!(
            world.get_object(&url, None).status,
            200,
            "object routes are not rate limited"
        );
    }
    assert_eq!(
        world.reader.json("GET", &world.path(""), None).status,
        429,
        "the API is still throttled"
    );
}

#[test]
fn fetch_lookups_are_refused_over_the_monthly_egress_quota_and_plan_lookups_keep_working() {
    let world = World::start("egress", Options::default());
    let pack = frames::pack(world.cache_bytes, &[3_000]);
    let key = frames::lookup_id();
    world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &pack,
        &[Entry::new(key, 0)],
    );
    let quota = world.server.admin_call(
        "PUT",
        &format!("/admin/v1/tenants/{}/quota", world.tenant),
        Some(&json!({"egress_bytes": 1_000, "rate": 50, "burst": 200})),
    );
    assert_eq!(quota.status, 200);

    let (bytes, shape) = world.fetch(&world.reader, &[key]);
    assert_eq!(
        format::LookupResponse::decode(&bytes, &shape)
            .expect("OXLR")
            .hits
            .len(),
        1
    );
    let month = "2000-01";
    let flushed = world
        .server
        .admin_call("GET", &format!("/admin/v1/usage?month={month}"), None);
    assert_eq!(
        flushed.status, 200,
        "reading usage flushes this node's counters"
    );

    let (frame, _) = frames::lookup(&[key], true, true, true, false);
    let refused = world.reader.binary("POST", &world.path("/lookup"), &frame);
    assert_eq!(
        (refused.status, refused.error_code().as_str()),
        (403, "quota_exceeded")
    );
    let (frame, shape) = frames::lookup(&[key], false, false, true, false);
    let plan = world.reader.binary("POST", &world.path("/lookup"), &frame);
    assert_eq!(plan.status, 200, "plan mode keeps working");
    assert_eq!(
        format::LookupResponse::decode(&plan.body, &shape)
            .expect("OXLR")
            .hits
            .len(),
        1
    );
}

#[test]
fn a_cache_quota_is_bounded_by_the_tenants() {
    let world = World::build(
        "cache-quota-cap",
        Options::default(),
        json!({"hard_bytes": 1_000_000}),
        json!({}),
    );
    assert_eq!(
        world.info(&world.ci)["quota"]["hard_bytes"],
        1_000_000,
        "a cache without its own quota gets the tenant's, not the 20 GiB default"
    );
    let above = world.admin.json(
        "POST",
        "/v1/tenant/caches",
        Some(
            &json!({"display_name": "large", "owner_keys": [owner_key()],
                     "hard_bytes": 1_000_001}),
        ),
    );
    assert_eq!(above.status, 400, "a cache's quota above the tenant's");
    assert_eq!(above.error_code(), "bad_request");
    assert!(
        String::from_utf8_lossy(&above.body).contains("1000000"),
        "the refusal names the tenant's quota"
    );
    create_cache(&world.admin, "equal", json!({"hard_bytes": 1_000_000}));
    create_cache(&world.admin, "smaller", json!({"hard_bytes": 10}));
}

fn listed_quota(world: &World) -> (Value, Value) {
    let listed = world.admin.json("GET", "/v1/tenant/caches", None).json();
    let cache = listed["caches"]
        .as_array()
        .expect("caches")
        .iter()
        .find(|cache| cache["id"] == world.cache.as_str())
        .expect("the cache is listed")
        .clone();
    (cache["hard_bytes"].clone(), cache["own_hard_bytes"].clone())
}

fn set_tenant_quota(world: &World, hard_bytes: u64) {
    let changed = world.server.admin_call(
        "PUT",
        &format!("/admin/v1/tenants/{}/quota", world.tenant),
        Some(&json!({"hard_bytes": hard_bytes, "rate": 50, "burst": 200})),
    );
    assert_eq!(changed.status, 200);
}

#[test]
fn a_cache_without_its_own_quota_follows_the_tenants_and_an_own_one_is_at_most_it() {
    let world = World::build(
        "cache-quota-follows",
        Options::default(),
        json!({"hard_bytes": 1_000_000}),
        json!({}),
    );
    let quota = world.info(&world.ci)["quota"].clone();
    assert_eq!(
        (&quota["hard_bytes"], &quota["own_hard_bytes"]),
        (&json!(1_000_000), &Value::Null)
    );
    assert_eq!(listed_quota(&world), (json!(1_000_000), Value::Null));
    let over = world.reserve(&world.ci, "trusted", 1_500_000);
    assert_eq!(over.json()["packs"][0]["status"], "quota_exceeded");

    set_tenant_quota(&world, 3_000_000);
    assert_eq!(
        world.info(&world.ci)["quota"]["hard_bytes"],
        3_000_000,
        "a raised tenant quota applies to the cache at once"
    );
    assert_eq!(listed_quota(&world), (json!(3_000_000), Value::Null));
    let fits = world.reserve(&world.ci, "trusted", 1_500_000);
    assert_eq!(
        fits.json()["packs"][0]["status"],
        "ok",
        "admission follows the raised tenant quota"
    );

    let quota_path = format!("/v1/tenant/caches/{}/quota", world.cache);
    let above = world
        .admin
        .json("PUT", &quota_path, Some(&json!({"hard_bytes": 3_000_001})));
    assert_eq!(above.status, 400, "an own quota above the tenant's");
    assert!(
        String::from_utf8_lossy(&above.body).contains("3000000"),
        "the refusal names the tenant's quota"
    );
    let zero = world
        .admin
        .json("PUT", &quota_path, Some(&json!({"hard_bytes": 0})));
    assert_eq!(
        zero.status, 400,
        "an own quota of 0 would refuse every write"
    );
    let created_zero = world.admin.json(
        "POST",
        "/v1/tenant/caches",
        Some(&json!({"display_name": "zero", "hard_bytes": 0, "owner_keys": [owner_key()]})),
    );
    assert_eq!(
        created_zero.status, 400,
        "an own quota of 0 is refused at create too"
    );
    let missing = world.admin.json("PUT", &quota_path, Some(&json!({})));
    assert_eq!(
        missing.status, 400,
        "hard_bytes must be named, null to clear"
    );
    let member = world
        .ci
        .json("PUT", &quota_path, Some(&json!({"hard_bytes": 10})));
    assert_eq!(member.status, 403, "a member is not a tenant administrator");

    let own = world
        .admin
        .json("PUT", &quota_path, Some(&json!({"hard_bytes": 1_000_000})));
    assert_eq!(own.status, 200);
    assert_eq!(
        (&own.json()["hard_bytes"], &own.json()["own_hard_bytes"]),
        (&json!(1_000_000), &json!(1_000_000))
    );
    assert_eq!(listed_quota(&world), (json!(1_000_000), json!(1_000_000)));
    let held = world.reserve(&world.ci, "trusted", 4_096);
    assert_eq!(
        held.json()["packs"][0]["status"],
        "quota_exceeded",
        "1,500,000 pending bytes are over the cache's own 1,000,000"
    );

    let cleared = world
        .admin
        .json("PUT", &quota_path, Some(&json!({"hard_bytes": null})));
    assert_eq!(cleared.status, 200);
    assert_eq!(
        (
            &cleared.json()["hard_bytes"],
            &cleared.json()["own_hard_bytes"]
        ),
        (&json!(3_000_000), &Value::Null),
        "a cleared cache follows the tenant again"
    );
    let freed = world.reserve(&world.ci, "trusted", 4_096);
    assert_eq!(freed.json()["packs"][0]["status"], "ok");

    let own = world
        .admin
        .json("PUT", &quota_path, Some(&json!({"hard_bytes": 2_500_000})));
    assert_eq!(own.status, 200);
    set_tenant_quota(&world, 2_000_000);
    let quota = world.info(&world.ci)["quota"].clone();
    assert_eq!(
        (&quota["hard_bytes"], &quota["own_hard_bytes"]),
        (&json!(2_000_000), &json!(2_500_000)),
        "a tenant quota lowered below an own quota is in force; the own one stays stored"
    );
    assert_eq!(listed_quota(&world), (json!(2_000_000), json!(2_500_000)));
    set_tenant_quota(&world, 3_000_000);
    assert_eq!(
        listed_quota(&world),
        (json!(2_500_000), json!(2_500_000)),
        "the own quota is in force again once the tenant's rises above it"
    );
    let changes: Vec<Value> = world
        .server
        .stderr()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == "cache_quota_changed")
        .collect();
    assert_eq!(
        changes
            .iter()
            .map(|line| (line["cache"].clone(), line["own_hard_bytes"].clone()))
            .collect::<Vec<_>>(),
        [json!(1_000_000), Value::Null, json!(2_500_000)]
            .map(|own| (json!(world.cache), own))
            .to_vec(),
        "each change leaves an audit line, a refusal none"
    );
}

const DAY: i64 = 24 * 60 * 60;
const ENTRY: usize = 11_500;
/// Under a user's personal cap of 10% of the quota, pack header included.
const PERSONAL: usize = 9_000;

fn set_clock(file: &Path, at: i64) {
    let output = Command::new("date")
        .args(["-u", "-d", &format!("@{at}"), "+%Y-%m-%d %H:%M:%S"])
        .output()
        .expect("date");
    assert!(output.status.success(), "date failed");
    let next = file.with_extension("next");
    std::fs::write(&next, output.stdout).expect("clock file");
    std::fs::rename(&next, file).expect("clock file");
}

/// A tenant with a quota of 100,000 bytes and a clock the test moves a day at a time.
struct Crowded {
    world: World,
    clock: PathBuf,
    start: i64,
}

impl Crowded {
    fn start(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{name}-clock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("clock dir");
        let clock = dir.join("clock");
        let start = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_secs(),
        )
        .expect("seconds");
        // The tie test stays within one access day; the clock stays near real time for S3.
        let start = match start % DAY > DAY - 60 {
            true => {
                std::thread::sleep(std::time::Duration::from_secs(61));
                start + 61
            }
            false => start,
        };
        set_clock(&clock, start);
        let world = World::build(
            name,
            Options {
                clock_file: Some(clock.clone()),
                ..Options::default()
            },
            json!({"hard_bytes": 100_000}),
            json!({}),
        );
        Self {
            world,
            clock,
            start,
        }
    }

    fn day(&self, day: i64) {
        self.at(day * DAY);
    }

    /// Seconds after the start.
    fn at(&self, seconds: i64) {
        set_clock(&self.clock, self.start + seconds);
    }

    /// A second cache of the tenant, and a client of it holding `scopes`.
    fn second_cache(&self, scopes: &[&str]) -> (String, Client) {
        let id = create_cache(&self.world.admin, "second", json!({}));
        let created = token(&self.world.admin, "second-user", scopes, &[&id]);
        let client = self
            .world
            .admin
            .with_token(created["token"].as_str().expect("token"));
        (id, client)
    }

    /// Publishes one entry of `size` bytes and returns its lookup id.
    fn put(&self, client: &Client, cache: &str, ns: format::Namespace, size: usize) -> [u8; 32] {
        let bytes = format::CacheId::from_text(cache).expect("cache id").0;
        let id = frames::lookup_id();
        self.world.publish_in(
            client,
            cache,
            ns,
            &frames::pack(bytes, &[size]),
            &[Entry::new(id, 0)],
        );
        id
    }

    fn live(&self) -> u64 {
        let listed = self
            .world
            .admin
            .json("GET", "/v1/tenant/caches", None)
            .json();
        listed["caches"]
            .as_array()
            .expect("caches")
            .iter()
            .map(|cache| cache["live_bytes"].as_u64().expect("live bytes"))
            .sum()
    }

    fn live_of(&self, cache: &str) -> u64 {
        let listed = self
            .world
            .admin
            .json("GET", "/v1/tenant/caches", None)
            .json();
        listed["caches"]
            .as_array()
            .expect("caches")
            .iter()
            .find(|listed| listed["id"] == cache)
            .expect("cache")["live_bytes"]
            .as_u64()
            .expect("live bytes")
    }

    fn evicted_down_to_80_percent(&self) {
        assert!(
            wait_until(std::time::Duration::from_secs(30), || self.live() <= 80_000),
            "the tenant is evicted down to 80% of its quota: {}",
            self.live()
        );
    }

    /// Whether `client` finds `id` in its cache, in the namespace.
    fn present(&self, client: &Client, cache: &str, id: [u8; 32], ns: format::Namespace) -> bool {
        let trusted = matches!(ns, format::Namespace::Trusted);
        let (frame, shape) = frames::lookup(&[id], false, false, trusted, !trusted);
        let answer = client.binary("POST", &format!("/v1/caches/{cache}/lookup"), &frame);
        format::LookupResponse::decode(&answer.body, &shape)
            .expect("OXLR")
            .hits
            .len()
            == 1
    }
}

#[test]
fn gc_makes_room_across_a_tenants_caches_oldest_entry_first_when_together_they_near_its_quota() {
    let crowd = Crowded::start("tenant-eviction");
    let world = &crowd.world;
    let (second, second_ci) = crowd.second_cache(&["read", "write:trusted"]);
    let trusted = format::Namespace::Trusted;
    let first = world.cache.clone();
    crowd.day(0);
    let a_oldest = crowd.put(&world.ci, &first, trusted, ENTRY);
    crowd.day(1);
    let b_older = crowd.put(&second_ci, &second, trusted, ENTRY);
    crowd.day(4);
    let a_newer = crowd.put(&world.ci, &first, trusted, ENTRY);
    crowd.day(8);
    let mut later = Vec::new();
    for _ in 0..3 {
        later.push((
            &world.ci,
            &first,
            crowd.put(&world.ci, &first, trusted, ENTRY),
        ));
    }
    for _ in 0..2 {
        later.push((
            &second_ci,
            &second,
            crowd.put(&second_ci, &second, trusted, ENTRY),
        ));
    }
    assert_eq!(crowd.live(), 8 * ENTRY as u64, "92% of the quota together");

    crowd.evicted_down_to_80_percent();
    assert!(
        crowd.live() >= 80_000 - ENTRY as u64,
        "at most one entry below the low watermark: {}",
        crowd.live()
    );
    assert!(
        !crowd.present(&world.ci, &first, a_oldest, trusted),
        "the oldest entry of all goes"
    );
    assert!(
        !crowd.present(&second_ci, &second, b_older, trusted),
        "the next oldest, in the other cache, goes before a newer entry of the first"
    );
    assert!(
        crowd.present(&world.ci, &first, a_newer, trusted),
        "an entry newer than the target needs stays"
    );
    for (client, cache, id) in later {
        assert!(
            crowd.present(client, cache, id, trusted),
            "a newer entry stays"
        );
    }
    let room = world.reserve(&world.ci, "trusted", 15_000);
    assert_eq!(
        room.json()["packs"][0]["status"],
        "ok",
        "a trusted upload fits in the room made"
    );
}

#[test]
fn gc_breaks_a_tie_of_access_days_by_creation_time_across_caches() {
    let crowd = Crowded::start("tenant-eviction-ties");
    let world = &crowd.world;
    let (second, second_ci) = crowd.second_cache(&["read", "write:trusted"]);
    let trusted = format::Namespace::Trusted;
    let first = world.cache.clone();
    let mut early = Vec::new();
    let mut late = Vec::new();
    for (seconds, cache, client) in [
        (1, &first, &world.ci),
        (2, &second, &second_ci),
        (3, &first, &world.ci),
        (4, &second, &second_ci),
    ] {
        crowd.at(seconds);
        let id = crowd.put(client, cache, trusted, ENTRY);
        match seconds {
            1 | 2 => early.push((client, cache, id)),
            _ => late.push((client, cache, id)),
        }
    }
    crowd.day(3);
    let mut newer = Vec::new();
    for _ in 0..2 {
        newer.push((
            &world.ci,
            &first,
            crowd.put(&world.ci, &first, trusted, ENTRY),
        ));
        newer.push((
            &second_ci,
            &second,
            crowd.put(&second_ci, &second, trusted, ENTRY),
        ));
    }
    assert_eq!(crowd.live(), 8 * ENTRY as u64);

    crowd.evicted_down_to_80_percent();
    for (client, cache, id) in &early {
        assert!(
            !crowd.present(client, cache, *id, trusted),
            "the two entries created first on the oldest day go, one from each cache"
        );
    }
    for (client, cache, id) in late.iter().chain(&newer) {
        assert!(
            crowd.present(client, cache, *id, trusted),
            "a later entry stays"
        );
    }
}

#[test]
fn gc_evicts_every_personal_entry_of_one_cache_before_any_trusted_entry_of_another() {
    let crowd = Crowded::start("tenant-eviction-scopes");
    let world = &crowd.world;
    let (second, _) = crowd.second_cache(&["read"]);
    let (trusted, personal) = (format::Namespace::Trusted, format::Namespace::Personal);
    let first = world.cache.clone();
    crowd.day(0);
    let first_bytes = world.cache_bytes;
    let ids: Vec<[u8; 32]> = (0..4).map(|_| frames::lookup_id()).collect();
    let entries: Vec<Entry> = ids
        .iter()
        .enumerate()
        .map(|(n, id)| Entry::new(*id, u32::try_from(n).expect("small")))
        .collect();
    world.publish(
        &world.ci,
        trusted,
        &frames::pack(first_bytes, &[ENTRY; 4]),
        &entries,
    );
    let mut users = Vec::new();
    for day in 1..=5 {
        crowd.day(day);
        let created = token(
            &world.admin,
            &format!("dev-{day}"),
            &["read", "write:personal"],
            &[&second],
        );
        let user = world
            .admin
            .with_token(created["token"].as_str().expect("token"));
        let id = crowd.put(&user, &second, personal, PERSONAL);
        users.push((user, id));
    }
    assert_eq!(crowd.live(), 91_000, "91% of the quota together");

    crowd.evicted_down_to_80_percent();
    assert!(
        crowd.live() >= 80_000 - PERSONAL as u64,
        "at most one entry below the low watermark: {}",
        crowd.live()
    );
    assert_eq!(
        crowd.live_of(&first),
        4 * ENTRY as u64,
        "no trusted entry goes while a personal one remains"
    );
    for id in ids {
        assert!(crowd.present(&world.ci, &first, id, trusted));
    }
    let present: Vec<bool> = users
        .iter()
        .map(|(user, id)| crowd.present(user, &second, *id, personal))
        .collect();
    assert_eq!(
        present,
        [false, false, true, true, true],
        "the oldest personal entries go first"
    );
}

#[test]
fn a_tenant_holds_at_most_the_configured_number_of_caches() {
    let world = World::start(
        "cache-count",
        Options {
            extra: "[defaults]\nmax_caches = 3\n",
            ..Options::default()
        },
    );
    let second = create_cache(&world.admin, "second", json!({}));
    create_cache(&world.admin, "third", json!({}));
    let fourth = world.admin.json(
        "POST",
        "/v1/tenant/caches",
        Some(&json!({"display_name": "fourth", "owner_keys": [owner_key()]})),
    );
    assert_eq!(fourth.status, 403, "the fourth cache");
    assert_eq!(fourth.error_code(), "quota_exceeded");
    let again = world.admin.json(
        "POST",
        "/v1/tenant/caches",
        Some(&json!({"display_name": "third", "owner_keys": [owner_key()]})),
    );
    assert_eq!(again.status, 200, "the same cache again is not a new one");
    let deleted = world
        .admin
        .json("DELETE", &format!("/v1/tenant/caches/{second}"), None);
    assert_eq!(deleted.status, 202);
    create_cache(&world.admin, "fourth", json!({}));
}

#[test]
fn admission_stops_at_the_tenants_stored_ceiling_deleted_caches_included() {
    let world = World::build(
        "tenant-ceiling",
        Options::default(),
        json!({"hard_bytes": 100_000}),
        json!({}),
    );
    for name in ["gone-1", "gone-2", "gone-3"] {
        let cache = create_cache(&world.admin, name, json!({}));
        let created = token(&world.admin, name, &["read", "write:trusted"], &[&cache]);
        let writer = world
            .admin
            .with_token(created["token"].as_str().expect("token"));
        let reserved = world.reserve_bytes_in(&writer, &cache, "trusted", &vec![1; 90_000]);
        assert_eq!(reserved.json()["packs"][0]["status"], "ok", "{name}");
        let deleted = world
            .admin
            .json("DELETE", &format!("/v1/tenant/caches/{cache}"), None);
        assert_eq!(deleted.status, 202);
    }
    let over = world.reserve(&world.ci, "trusted", 90_000);
    assert_eq!(
        over.json()["packs"][0]["status"],
        "quota_exceeded",
        "270,000 stored bytes of deleted caches and 90,000 more pass three times the \
         tenant's 100,000"
    );
    let under = world.reserve(&world.ci, "trusted", 20_000);
    assert_eq!(
        under.json()["packs"][0]["status"],
        "ok",
        "290,000 stay within the ceiling"
    );
}
