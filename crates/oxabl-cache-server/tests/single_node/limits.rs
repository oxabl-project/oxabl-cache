//! Size limits enforced while streaming, quotas and the per-tenant rate.

use crate::support::fixture::{World, create_cache, owner_key, token, wait_until};
use crate::support::frames::{self, Entry};
use crate::support::http::{connect, head_text, read_response, request};
use crate::support::server::Options;
use oxabl_cache_format as format;
use serde_json::{Value, json};
use std::io::Write;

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

#[test]
fn gc_makes_room_across_a_tenants_caches_when_together_they_near_its_quota() {
    let world = World::build(
        "tenant-eviction",
        Options::default(),
        json!({"hard_bytes": 100_000}),
        json!({}),
    );
    let second = create_cache(&world.admin, "second", json!({}));
    let created = token(&world.admin, "ci-2", &["read", "write:trusted"], &[&second]);
    let second_ci = world
        .admin
        .with_token(created["token"].as_str().expect("token"));
    let second_bytes = format::CacheId::from_text(&second).expect("cache id").0;
    let entries: Vec<Entry> = (0..4).map(|n| Entry::new(frames::lookup_id(), n)).collect();
    world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &frames::pack(world.cache_bytes, &[11_500; 4]),
        &entries,
    );
    let entries: Vec<Entry> = (0..4).map(|n| Entry::new(frames::lookup_id(), n)).collect();
    world.publish_in(
        &second_ci,
        &second,
        format::Namespace::Trusted,
        &frames::pack(second_bytes, &[11_500; 4]),
        &entries,
    );
    let live = || -> u64 {
        let listed = world.admin.json("GET", "/v1/tenant/caches", None).json();
        listed["caches"]
            .as_array()
            .expect("caches")
            .iter()
            .map(|cache| cache["live_bytes"].as_u64().expect("live bytes"))
            .sum()
    };
    assert!(
        wait_until(std::time::Duration::from_secs(30), || live() <= 80_000),
        "two caches at 46% of the tenant's quota each, 92% together, are evicted down to          80% of it: {}",
        live()
    );
    assert!(live() > 0, "only down to the low watermark");
    let room = world.reserve(&world.ci, "trusted", 15_000);
    assert_eq!(
        room.json()["packs"][0]["status"],
        "ok",
        "a trusted upload fits in the room made"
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
