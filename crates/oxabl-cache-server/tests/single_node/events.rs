//! The event sink: the server posts signed batches of outbox events to `[notify] url`, retries
//! what the receiver did not take, resumes after a restart, raises a threshold event once per
//! crossing, raises nothing for a change that rolled back, and never follows a redirect or
//! calls a private address. Without `[notify]` it writes no event at all.

use crate::support::backend::Backend;
use crate::support::cli::run;
use crate::support::fixture::{World, token};
use crate::support::frames;
use crate::support::server::{Options, Server};
use crate::support::sink::{ADDRESSES, ELSEWHERE, NAME, RECEIVER, SECRET, Sink};
use crate::support::{rows, statements};
use oxabl_cache_e2e::fake_dns::FakeDns;
use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::receiver::{Delivery, Receiver, Reply};
use oxabl_cache_format as format;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Long enough for a 5 s delivery tick and a retry or two.
const DELIVERY: Duration = Duration::from_secs(45);
/// Longer than one delivery tick: what has not arrived by then was not sent.
const QUIET: Duration = Duration::from_secs(7);
const DAY: i64 = 24 * 60 * 60;

fn now() -> i64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    i64::try_from(secs).expect("seconds")
}

fn set_status(server: &Server, tenant: &str, status: &str) -> u16 {
    server
        .admin_call(
            "PATCH",
            &format!("/admin/v1/tenants/{tenant}"),
            Some(&json!({"status": status})),
        )
        .status
}

fn suspend(server: &Server, tenant: &str) {
    assert_eq!(set_status(server, tenant, "suspended"), 200, "suspend");
}

/// The value of the series `series` (name and labels, as rendered) on the metrics page.
fn metric(server: &Server, series: &str) -> Option<f64> {
    server.metrics_text().lines().find_map(|line| {
        line.strip_prefix(series)
            .and_then(|rest| rest.strip_prefix(' '))
            .and_then(|value| value.parse().ok())
    })
}

/// Counts of quota notices: the tenant's warnings and full notices, then the cache's.
type Notices = (i64, i64, i64, i64);

/// Outbox rows matching `filter`, an SQL condition.
fn outbox(server: &Server, filter: &str) -> i64 {
    rows::count(
        server,
        &format!("SELECT COUNT(*) FROM event_outbox WHERE {filter}"),
    )
}

fn wait_for_rows(server: &Server, filter: &str, expected: i64) -> i64 {
    let started = std::time::Instant::now();
    let mut found = outbox(server, filter);
    while found != expected && started.elapsed() < DELIVERY {
        std::thread::sleep(Duration::from_millis(100));
        found = outbox(server, filter);
    }
    found
}

fn ids(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| event["id"].as_str().expect("an event id").to_owned())
        .collect()
}

#[test]
fn a_suspension_arrives_once_signed_and_carries_no_secret() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-signed");
    let world = World::start("events-signed", sink.options(Options::default()));
    let server = &world.server;
    let receiver = &sink.receiver;
    let before = now();
    suspend(server, &world.tenant);
    suspend(server, &world.tenant);
    assert!(
        receiver.wait_until(DELIVERY, |r| !r.accepted_of("tenant.suspended").is_empty()),
        "the suspension arrives"
    );
    std::thread::sleep(QUIET);
    let suspended = receiver.accepted_of("tenant.suspended");
    assert_eq!(
        suspended.len(),
        1,
        "a repeated suspension raises nothing: {suspended:?}"
    );
    let delivery: Delivery = receiver
        .deliveries()
        .into_iter()
        .find(|delivery| delivery.status == 200)
        .expect("a delivery");
    assert_eq!(
        (delivery.method.as_str(), delivery.path.as_str()),
        ("POST", "/hooks/cache")
    );
    assert_eq!(delivery.header("content-type"), Some("application/json"));
    assert!(
        delivery.signed_by(SECRET),
        "signed with the configured secret"
    );
    assert!(
        !delivery.signed_by("another-secret-the-receiver-might-hold-0000"),
        "another secret does not verify"
    );
    let mut tampered = delivery.clone();
    tampered.body = String::from_utf8(delivery.body.clone())
        .expect("utf8")
        .replace("tenant.suspended", "tenant.suspendeD")
        .into_bytes();
    assert!(
        !tampered.signed_by(SECRET),
        "a changed body does not verify"
    );
    let timestamp: i64 = delivery
        .header("oxabl-cache-timestamp")
        .expect("a timestamp")
        .parse()
        .expect("unix seconds");
    assert!(
        (before - 5..=now() + 5).contains(&timestamp),
        "the timestamp is the time of signing: {timestamp}"
    );
    let event = &suspended[0];
    assert!(
        event["id"].as_str().is_some_and(|id| id.starts_with("e_")),
        "{event}"
    );
    assert_eq!(event["tenant"], world.tenant.as_str());
    assert_eq!(event["data"]["tenant"], world.tenant.as_str());
    let at = event["data"]["suspended_at"]
        .as_i64()
        .expect("suspended_at");
    assert!((before - 5..=now() + 5).contains(&at), "{event}");
    assert_eq!(event["created_at"], json!(at));

    assert_eq!(set_status(server, &world.tenant, "active"), 200);
    suspend(server, &world.tenant);
    assert!(
        receiver.wait_until(DELIVERY, |r| r.accepted_of("tenant.suspended").len() == 2),
        "a new suspension after a resume is a new event"
    );
    let all = ids(&receiver.accepted_of("tenant.suspended"));
    assert_ne!(all[0], all[1], "each event has its own id");
    assert_eq!(
        metric(
            server,
            "oxabl_cache_events_delivered_total{kind=\"tenant.suspended\"}"
        ),
        Some(2.0)
    );

    let bodies: String = receiver
        .deliveries()
        .iter()
        .map(|delivery| String::from_utf8_lossy(&delivery.body).into_owned())
        .collect();
    for (what, secret) in [
        ("the signing secret", SECRET),
        ("the operator token", server.operator.as_str()),
        ("the tenant admin token", world.admin.token.as_str()),
    ] {
        let tail = secret.rsplit('_').next().expect("secret part");
        assert!(!bodies.contains(tail), "{what} reached a payload");
    }
    assert!(
        !server.stderr().contains(SECRET),
        "the signing secret reached the log"
    );
}

#[test]
fn a_failed_post_is_retried_until_the_receiver_takes_it() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-retry");
    let receiver = &sink.receiver;
    receiver.answer_next(vec![Reply::Status(500), Reply::Status(503)]);
    let world = World::start("events-retry", sink.options(Options::default()));
    let server = &world.server;
    suspend(server, &world.tenant);
    assert!(
        receiver.wait_until(Duration::from_secs(90), |r| {
            !r.accepted_of("tenant.suspended").is_empty()
        }),
        "delivered once the receiver takes it"
    );
    let deliveries = receiver.deliveries();
    let statuses: Vec<u16> = deliveries.iter().map(|delivery| delivery.status).collect();
    assert_eq!(
        statuses,
        vec![500, 503, 200],
        "two failures, then delivered"
    );
    let sent: Vec<Vec<String>> = deliveries
        .iter()
        .map(|delivery| ids(&delivery.events()))
        .collect();
    assert!(
        sent.iter().all(|batch| *batch == sent[0]),
        "every attempt carries the same event: {sent:?}"
    );
    assert!(
        deliveries.iter().all(|delivery| delivery.signed_by(SECRET)),
        "every attempt is signed"
    );
    assert_eq!(
        metric(server, "oxabl_cache_events_failed_total{reason=\"status\"}"),
        Some(2.0)
    );
    let settled = |server: &Server| {
        metric(server, "oxabl_cache_events_pending") == Some(0.0)
            && metric(
                server,
                "oxabl_cache_events_delivered_total{kind=\"tenant.suspended\"}",
            ) == Some(1.0)
    };
    let started = std::time::Instant::now();
    while !settled(server) && started.elapsed() < DELIVERY {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(settled(server), "{}", server.metrics_text());
}

#[test]
fn a_restart_in_the_middle_of_a_backlog_delivers_the_rest_once_per_event() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-restart");
    let receiver = &sink.receiver;
    receiver.answer_next(vec![Reply::Status(200)]);
    receiver.answer(Reply::Status(500));
    let mut world = World::start("events-restart", sink.options(Options::default()));
    let others = [
        world.server.create_tenant("globex", json!({})),
        world.server.create_tenant("initech", json!({})),
    ];
    suspend(&world.server, &world.tenant);
    assert!(
        receiver.wait_until(DELIVERY, |r| r.accepted().len() == 1),
        "the first event is delivered"
    );
    for tenant in &others {
        suspend(&world.server, tenant);
    }
    assert!(
        receiver.wait_until(DELIVERY, |r| {
            r.deliveries()
                .iter()
                .any(|delivery| delivery.status == 500 && delivery.events().len() == 2)
        }),
        "the backlog is attempted and refused"
    );
    assert!(world.server.stop().success(), "a graceful stop");
    receiver.answer(Reply::Status(200));
    world.server.restart();
    assert!(
        receiver.wait_until(DELIVERY, |r| r.accepted().len() >= 3),
        "the restarted server delivers the backlog"
    );
    std::thread::sleep(QUIET);
    let mut counts: HashMap<String, usize> = HashMap::new();
    for id in ids(&receiver.accepted()) {
        *counts.entry(id).or_default() += 1;
    }
    assert_eq!(counts.len(), 3, "three events: {counts:?}");
    assert!(
        counts.values().all(|count| *count == 1),
        "each event is taken once: {counts:?}"
    );
    let tenants: Vec<Value> = receiver
        .accepted()
        .iter()
        .map(|event| event["tenant"].clone())
        .collect();
    for tenant in others.iter().chain([&world.tenant]) {
        assert!(tenants.contains(&json!(tenant)), "{tenant} in {tenants:?}");
    }
    assert_eq!(outbox(&world.server, "delivered_at IS NULL"), 0);
}

/// Writes `at`, unix seconds, to the server's clock file.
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

#[test]
fn a_token_is_noticed_at_14_and_3_days_once_each() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("events-tokens-clock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("clock dir");
    let clock = dir.join("clock");
    let start = now();
    set_clock(&clock, start);
    let sink = Sink::start("events-tokens");
    let world = World::start(
        "events-tokens",
        sink.options(Options {
            clock_file: Some(clock.clone()),
            ..Options::default()
        }),
    );
    let server = &world.server;
    let make = |name: &str, days: i64| {
        let created = world.admin.json(
            "POST",
            "/v1/tenant/tokens",
            Some(
                &json!({"name": name, "scopes": ["read"], "caches": [world.cache],
                         "expires_in_days": days}),
            ),
        );
        assert_eq!(created.status, 201);
        created.json()["id"].as_str().expect("id").to_owned()
    };
    let long = make("long", 30);
    let short = make("short", 10);
    let notices = |token: &str| {
        outbox(
            server,
            &format!("kind = 'token.expiring' AND data LIKE '%\"token\":\"{token}\"%'"),
        )
    };
    let settle = || std::thread::sleep(Duration::from_millis(1500));

    settle();
    assert_eq!(
        (notices(&long), notices(&short)),
        (0, 0),
        "no threshold reached; a 10-day token is never 14 days from its expiry"
    );
    set_clock(&clock, start + 8 * DAY);
    assert_eq!(
        wait_for_rows(
            server,
            &format!("kind = 'token.expiring' AND data LIKE '%{short}%'"),
            1
        ),
        1,
        "the short token, 2 days before its expiry"
    );
    assert_eq!(notices(&long), 0);
    set_clock(&clock, start + 17 * DAY);
    assert_eq!(
        wait_for_rows(
            server,
            &format!("kind = 'token.expiring' AND data LIKE '%{long}%'"),
            1
        ),
        1,
        "the long token, 13 days before its expiry"
    );
    set_clock(&clock, start + 18 * DAY);
    settle();
    assert_eq!(
        (notices(&long), notices(&short)),
        (1, 1),
        "no repeat a day later"
    );
    set_clock(&clock, start + 28 * DAY);
    assert_eq!(
        wait_for_rows(
            server,
            &format!("kind = 'token.expiring' AND data LIKE '%{long}%'"),
            2
        ),
        2,
        "the long token again, 2 days before its expiry"
    );
    set_clock(&clock, start + 29 * DAY);
    settle();
    assert_eq!((notices(&long), notices(&short)), (2, 1), "no repeat");

    let ours = |r: &Receiver| -> Vec<(String, i64)> {
        r.accepted_of("token.expiring")
            .iter()
            .filter(|event| event["data"]["token"] == long || event["data"]["token"] == short)
            .map(|event| {
                (
                    event["data"]["token"].as_str().expect("token").to_owned(),
                    event["data"]["days"].as_i64().expect("days"),
                )
            })
            .collect()
    };
    assert!(
        sink.receiver.wait_until(DELIVERY, |r| ours(r).len() == 3),
        "the three notices arrive"
    );
    let mut got = ours(&sink.receiver);
    got.sort();
    let mut want = vec![(short.clone(), 3), (long.clone(), 14), (long.clone(), 3)];
    want.sort();
    assert_eq!(got, want);
    let long_event = sink
        .receiver
        .accepted_of("token.expiring")
        .into_iter()
        .find(|event| event["data"]["token"] == long)
        .expect("the long token's notice");
    assert_eq!(long_event["data"]["tenant"], world.tenant.as_str());
    assert_eq!(
        long_event["data"]["expires_at"],
        json!(start + 30 * DAY),
        "{long_event}"
    );
    assert!(
        long_event["data"]["principal"]
            .as_str()
            .is_some_and(|principal| principal.starts_with("p_"))
    );

    set_clock(&clock, start + 40 * DAY);
    assert_eq!(
        wait_for_rows(server, "delivered_at IS NOT NULL", 0),
        0,
        "delivered events are purged after a week"
    );
}

#[test]
fn a_quota_notice_repeats_only_after_usage_falls_below_75_percent() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-quota");
    // Eviction only above 100%: the steps lower the limit in force below the live bytes, and
    // this test counts notices of those bytes, which eviction at 90% would delete.
    let world = World::build(
        "events-quota",
        sink.options(Options {
            extra: "[defaults]\nsoft_quota_ratio = 1.0\n",
            ..Options::default()
        }),
        json!({}),
        json!({"hard_bytes": 3_700}),
    );
    let server = &world.server;
    let pack = frames::pack(world.cache_bytes, &[3_000]);
    world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &pack,
        &[frames::Entry::new(frames::lookup_id(), 0)],
    );
    assert_eq!(
        world.info(&world.ci)["quota"]["live_bytes"],
        3_000,
        "the usage the steps below are computed from"
    );
    assert_eq!(
        wait_for_rows(server, "kind = 'quota.warning'", 1),
        1,
        "the cache at 81% of its quota"
    );
    let tenant_quota = |bytes: u64| {
        let set = server.admin_call(
            "PUT",
            &format!("/admin/v1/tenants/{}/quota", world.tenant),
            Some(&json!({"hard_bytes": bytes, "rate": 50, "burst": 200})),
        );
        assert_eq!(set.status, 200);
    };
    let tenant_notices = |kind: &str| {
        outbox(
            server,
            &format!("kind = '{kind}' AND data LIKE '%\"cache\":null%'"),
        )
    };
    let cache_notices = |kind: &str| {
        outbox(
            server,
            &format!("kind = '{kind}' AND data NOT LIKE '%\"cache\":null%'"),
        )
    };
    let counts = || {
        (
            tenant_notices("quota.warning"),
            tenant_notices("quota.full"),
            cache_notices("quota.warning"),
            cache_notices("quota.full"),
        )
    };
    // The cache's limit is the smaller of its own 3,700 and the tenant's quota.
    let steps: [(u64, Notices, &str); 7] = [
        (
            3_529,
            (1, 0, 1, 0),
            "85%: a warning; the cache, at 85% of 3,529, was already warned",
        ),
        (
            3_896,
            (1, 0, 1, 0),
            "77%: no new notice above 75%; the cache is at 81% of its own 3,700",
        ),
        (3_333, (1, 0, 1, 0), "90%: still warned"),
        (
            3_000,
            (1, 1, 1, 1),
            "100%: full, and the cache too, whose limit is the tenant's 3,000",
        ),
        (3_797, (1, 1, 1, 1), "79%: no new notice"),
        (
            4_285,
            (1, 1, 1, 1),
            "70%: below 75%, nothing raised; the cache stays at 81% of its own",
        ),
        (
            3_614,
            (2, 1, 1, 1),
            "83%: a warning again after the fall below 75%",
        ),
    ];
    for (bytes, want, why) in steps {
        tenant_quota(bytes);
        let started = std::time::Instant::now();
        let mut got = counts();
        while got != want && started.elapsed() < DELIVERY {
            std::thread::sleep(Duration::from_millis(100));
            got = counts();
        }
        std::thread::sleep(Duration::from_millis(1500));
        got = counts();
        assert_eq!(got, want, "{why}");
    }
    assert!(
        sink.receiver.wait_until(DELIVERY, |r| {
            r.accepted_of("quota.warning").len() == 3 && r.accepted_of("quota.full").len() == 2
        }),
        "the notices arrive"
    );
    let full = |cache: Value| {
        sink.receiver
            .accepted_of("quota.full")
            .into_iter()
            .find(|event| event["data"]["cache"] == cache)
            .expect("a full notice")
    };
    assert_eq!(
        full(Value::Null)["data"],
        json!({"tenant": world.tenant, "cache": null, "used_bytes": 3_000, "quota_bytes": 3_000})
    );
    let cache_full = full(json!(world.cache));
    assert_eq!(
        cache_full["data"]["quota_bytes"], 3_000,
        "the cache's notice names the limit in force, the tenant's"
    );
    let cache = sink
        .receiver
        .accepted_of("quota.warning")
        .into_iter()
        .find(|event| event["data"]["cache"] == world.cache.as_str())
        .expect("the cache's warning");
    // The warning counts live plus pending bytes, and a scan may run while the pack is
    // reserved and not yet committed: then it reports the whole object, not its segments.
    let used = cache["data"]["used_bytes"].as_u64().expect("used bytes");
    assert!(
        used == 3_000 || used == pack.bytes.len() as u64,
        "the committed segments or the reserved pack: {used}"
    );
    assert_eq!(
        cache["data"],
        json!({"tenant": world.tenant, "cache": world.cache,
               "used_bytes": used, "quota_bytes": 3_700})
    );
}

#[test]
fn a_quota_warning_counts_a_reserved_pack_as_used() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-quota-pending");
    let world = World::build(
        "events-quota-pending",
        sink.options(Options::default()),
        json!({}),
        json!({"hard_bytes": 3_700}),
    );
    let pack = frames::pack(world.cache_bytes, &[3_000]);
    let size = pack.bytes.len() as u64;
    assert!(size > 3_000, "the object is larger than its segments");
    let reserved = world.reserve_bytes(&world.ci, "trusted", &pack.bytes);
    assert_eq!(reserved.status, 200);
    let slot = reserved.json()["packs"][0].clone();
    assert_eq!(slot["status"], "ok", "{slot}");
    assert_eq!(world.put_slot(&slot, &pack.bytes).status, 200);
    let quota = world.info(&world.ci)["quota"].clone();
    assert_eq!(quota["live_bytes"], 0, "{quota}");
    assert_eq!(quota["pending_bytes"], size, "{quota}");

    assert!(
        sink.receiver
            .wait_until(DELIVERY, |r| !r.accepted_of("quota.warning").is_empty()),
        "a warning for the reserved pack"
    );
    let warning = sink.receiver.accepted_of("quota.warning")[0].clone();
    assert_eq!(
        warning["data"],
        json!({"tenant": world.tenant, "cache": world.cache,
               "used_bytes": size, "quota_bytes": 3_700}),
        "admission counts a reservation, so does the notice"
    );

    let pack_id = slot["pack_id"].as_str().expect("pack id");
    let entries = [frames::Entry::new(frames::lookup_id(), 0)];
    let committed = world.commit(
        &world.ci,
        pack_id,
        &frames::commit(format::Namespace::Trusted, &pack, &entries),
    );
    assert_eq!(committed.status, 200);
    let quota = world.info(&world.ci)["quota"].clone();
    assert_eq!(quota["live_bytes"], 3_000, "{quota}");
    assert_eq!(quota["pending_bytes"], 0, "{quota}");
}

/// A trigger that refuses every change of a tenant's status, as a failing database would.
fn refuse_status_changes(server: &Server) {
    let sql = match crate::BACKEND {
        Backend::Sqlite => {
            "CREATE TRIGGER refuse_status BEFORE UPDATE OF status ON tenants
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END;"
        }
        Backend::Postgres => {
            "CREATE FUNCTION refuse_status() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE EXCEPTION 'refused by the test'; END $$;
             CREATE TRIGGER refuse_status BEFORE UPDATE OF status ON tenants
             FOR EACH ROW EXECUTE FUNCTION refuse_status();"
        }
    };
    statements::execute(server, sql);
}

fn allow_status_changes(server: &Server) {
    let sql = match crate::BACKEND {
        Backend::Sqlite => "DROP TRIGGER refuse_status;",
        Backend::Postgres => {
            "DROP TRIGGER refuse_status ON tenants; DROP FUNCTION refuse_status();"
        }
    };
    statements::execute(server, sql);
}

#[test]
fn a_suspension_that_rolls_back_sends_nothing() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-rollback");
    let world = World::start("events-rollback", sink.options(Options::default()));
    let server = &world.server;
    refuse_status_changes(server);
    let status = set_status(server, &world.tenant, "suspended");
    assert!(status >= 500, "the database refused the change: {status}");
    std::thread::sleep(QUIET);
    assert_eq!(outbox(server, "1 = 1"), 0, "the event rolled back with it");
    assert!(
        sink.receiver.accepted().is_empty(),
        "{:?}",
        sink.receiver.accepted()
    );
    allow_status_changes(server);
    suspend(server, &world.tenant);
    assert!(
        sink.receiver
            .wait_until(DELIVERY, |r| r.accepted_of("tenant.suspended").len() == 1),
        "the change that commits is sent"
    );
}

#[test]
fn without_a_sink_no_event_is_written() {
    let world = World::start("events-headless", Options::default());
    let server = &world.server;
    let other = server.create_tenant("globex", json!({}));
    suspend(server, &other);
    let made = token(&world.admin, "soon", &["read"], &[&world.cache]);
    assert!(made["token"].is_string());
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        outbox(server, "1 = 1"),
        0,
        "a headless server writes no event"
    );
    assert!(
        !server.metrics_text().contains("oxabl_cache_events_"),
        "and publishes no event metric"
    );
}

#[test]
fn a_redirect_is_never_followed() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-redirect");
    let elsewhere = Receiver::start(
        format!("{ELSEWHERE}:443").parse().expect("address"),
        &sink.ca,
        &[ELSEWHERE],
    );
    sink.receiver
        .answer(Reply::Redirect(format!("https://{ELSEWHERE}/hooks/cache")));
    let section = sink.section(
        &format!("https://{RECEIVER}/hooks/cache"),
        &[&format!("{RECEIVER}/32"), &format!("{ELSEWHERE}/32")],
        "",
    );
    let world = World::start(
        "events-redirect",
        sink.options_with(&section, Options::default()),
    );
    let server = &world.server;
    suspend(server, &world.tenant);
    assert!(
        sink.receiver
            .wait_until(DELIVERY, |r| r.deliveries().iter().any(|d| d.status == 302)),
        "the receiver redirects"
    );
    std::thread::sleep(QUIET);
    assert_eq!(
        elsewhere.connections(),
        0,
        "the redirect target, which the server may reach, is never called"
    );
    assert!(
        metric(
            server,
            "oxabl_cache_events_failed_total{reason=\"redirect\"}"
        )
        .is_some_and(|failed| failed >= 1.0),
        "{}",
        server.metrics_text()
    );
    assert_eq!(metric(server, "oxabl_cache_events_pending"), Some(1.0));
    assert!(sink.receiver.accepted().is_empty());
}

#[test]
fn a_name_that_resolves_to_a_private_address_is_refused_at_send() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let dns = runtime.block_on(FakeDns::start("127.0.0.1:0".parse().expect("address")));
    dns.set(NAME, ELSEWHERE);
    let sink = Sink::start("events-private");
    let decoy = Receiver::start(
        format!("{ELSEWHERE}:443").parse().expect("address"),
        &sink.ca,
        &[NAME],
    );
    let section = sink.section(
        &format!("https://{NAME}/hooks/cache"),
        &[&format!("{RECEIVER}/32")],
        &format!("dns_servers = [\"{}\"]", dns.addr),
    );
    let world = World::start(
        "events-private",
        sink.options_with(&section, Options::default()),
    );
    let server = &world.server;
    suspend(server, &world.tenant);
    let refused = |server: &Server| {
        metric(
            server,
            "oxabl_cache_events_failed_total{reason=\"refused_address\"}",
        )
        .is_some_and(|failed| failed >= 1.0)
    };
    let started = std::time::Instant::now();
    while !refused(server) && started.elapsed() < DELIVERY {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(refused(server), "{}", server.metrics_text());
    assert_eq!(
        decoy.connections(),
        0,
        "the private address is never connected to"
    );
    dns.set(NAME, RECEIVER);
    assert!(
        sink.receiver.wait_until(Duration::from_secs(90), |r| {
            r.accepted_of("tenant.suspended").len() == 1
        }),
        "the same name on an allowed address is delivered"
    );
    assert_eq!(decoy.connections(), 0);
    drop(runtime);
}

const BASE: &str = "[server]
listen = \"127.0.0.1:0\"
[metadata]
url = \"sqlite://{dir}/meta.db\"
[store]
kind = \"fs\"
root = \"{dir}/objects\"
[keys]
url_key_file = \"{dir}/url.key\"
";

/// The error `init` gives for the `[notify]` section `notify`, with the secret in the
/// environment; empty when the configuration is accepted.
fn refusal(name: &str, notify: &str, secret: &str) -> String {
    let output = run(
        name,
        &format!("{BASE}[notify]\n{notify}\n"),
        &["init"],
        &[("OXT_NOTIFY_SECRET", secret)],
    );
    if output.status.success() {
        return String::new();
    }
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_sink_url_that_is_not_https_on_a_public_address_is_refused_at_start() {
    let env = "secret_env = \"OXT_NOTIFY_SECRET\"";
    let accepted = refusal(
        "notify-good",
        &format!("url = \"https://hooks.example/hooks/cache\"\n{env}"),
        SECRET,
    );
    assert_eq!(accepted, "", "an https URL on a name is accepted");
    for (name, url, why) in [
        (
            "notify-http",
            "http://hooks.example/hooks/cache",
            "only https",
        ),
        ("notify-private", "https://10.0.0.5/hooks", "not allowed"),
        ("notify-loopback", "https://127.0.0.1/hooks", "not allowed"),
        ("notify-loopback6", "https://[::1]/hooks", "not allowed"),
        (
            "notify-metadata",
            "https://169.254.169.254/latest",
            "not allowed",
        ),
        (
            "notify-port",
            "https://hooks.example:8443/hooks",
            "port 443",
        ),
        (
            "notify-userinfo",
            "https://user:s3cr3t-pw@hooks.example/",
            "credentials",
        ),
    ] {
        let refused = refusal(name, &format!("url = \"{url}\"\n{env}"), SECRET);
        assert!(
            refused.contains("notify.url is refused") && refused.contains(why),
            "{url}: {refused}"
        );
        assert!(
            !refused.contains(url),
            "the refusal quotes the URL: {refused}"
        );
    }
    let allowed = refusal(
        "notify-allowed",
        &format!(
            "url = \"https://10.0.0.5/hooks\"\n{env}\nallowed_private_ranges = [\"10.0.0.0/24\"]"
        ),
        SECRET,
    );
    assert_eq!(allowed, "", "a private range the operator allows");
    let query = refusal(
        "notify-query",
        &format!("url = \"http://hooks.example/hooks?key=q-s3cr3t\"\n{env}"),
        SECRET,
    );
    assert!(!query.is_empty() && !query.contains("q-s3cr3t"), "{query}");

    let unsigned = refusal(
        "notify-unsigned",
        "url = \"https://hooks.example/\"",
        SECRET,
    );
    assert!(
        unsigned.contains("notify.secret_file or notify.secret_env"),
        "{unsigned}"
    );
    let lone = refusal("notify-lone", env, SECRET);
    assert!(lone.contains("need notify.url"), "{lone}");
    let both = refusal(
        "notify-both",
        &format!("url = \"https://hooks.example/\"\n{env}\nsecret_file = \"/nonexistent\""),
        SECRET,
    );
    assert!(both.contains("exclude each other"), "{both}");
    let short = "too-short-secret";
    let weak = refusal(
        "notify-short",
        &format!("url = \"https://hooks.example/\"\n{env}"),
        short,
    );
    assert!(
        weak.contains("at least 32 characters") && weak.contains("OXT_NOTIFY_SECRET"),
        "{weak}"
    );
    assert!(
        !weak.contains(short),
        "the refusal quotes the secret: {weak}"
    );
}

/// The checks of a cache whose limit in force is 100,000 bytes, taken from its tenant's
/// quota: `me` reports it, one user's personal bytes are at most 10% of it, and usage at
/// 82% of it raises one warning for the cache, naming it.
fn the_cache_is_held_to_100_000_bytes(world: &World, sink: &Sink, own_hard_bytes: Value) {
    let me = world.ci.json("GET", "/v1/me", None).json();
    let quota = &me["caches"][0]["quota"];
    assert_eq!(
        (&quota["hard_bytes"], &quota["own_hard_bytes"]),
        (&json!(100_000), &own_hard_bytes),
        "me reports the limit in force: {me}"
    );
    let over = world.reserve(&world.dev, "personal", 10_001);
    assert_eq!(
        over.json()["packs"][0]["status"],
        "quota_exceeded",
        "one user's personal bytes are at most 10% of the limit in force"
    );
    let under = world.reserve(&world.dev, "personal", 10_000);
    assert_eq!(under.json()["packs"][0]["status"], "ok", "10% fits");
    let pack = frames::pack(world.cache_bytes, &[72_000]);
    world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &pack,
        &[frames::Entry::new(frames::lookup_id(), 0)],
    );
    let warned = format!(
        "kind = 'quota.warning' AND data LIKE '%\"cache\":\"{}\"%'",
        world.cache
    );
    assert_eq!(
        wait_for_rows(&world.server, &warned, 1),
        1,
        "the cache at 82% of the limit in force is warned"
    );
    std::thread::sleep(QUIET);
    assert_eq!(outbox(&world.server, &warned), 1, "once");
    assert!(
        sink.receiver.wait_until(DELIVERY, |r| {
            r.accepted_of("quota.warning")
                .iter()
                .any(|event| event["data"]["cache"] == world.cache.as_str())
        }),
        "the cache's warning arrives"
    );
    let warning = sink
        .receiver
        .accepted_of("quota.warning")
        .into_iter()
        .find(|event| event["data"]["cache"] == world.cache.as_str())
        .expect("the cache's warning");
    assert_eq!(
        warning["data"]["quota_bytes"], 100_000,
        "the notice names the limit in force"
    );
}

#[test]
fn a_cache_that_follows_its_tenant_is_capped_warned_and_reported_by_the_tenants_quota() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-follow");
    let world = World::build(
        "events-follow",
        sink.options(Options::default()),
        json!({"hard_bytes": 100_000}),
        json!({}),
    );
    the_cache_is_held_to_100_000_bytes(&world, &sink, Value::Null);
}

#[test]
fn a_cache_whose_own_quota_is_above_a_lowered_tenant_quota_is_held_to_the_tenants() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let sink = Sink::start("events-own-above");
    let world = World::build(
        "events-own-above",
        sink.options(Options::default()),
        json!({"hard_bytes": 1_000_000}),
        json!({"hard_bytes": 1_000_000}),
    );
    let lowered = world.server.admin_call(
        "PUT",
        &format!("/admin/v1/tenants/{}/quota", world.tenant),
        Some(&json!({"hard_bytes": 100_000, "rate": 50, "burst": 200})),
    );
    assert_eq!(lowered.status, 200);
    the_cache_is_held_to_100_000_bytes(&world, &sink, json!(1_000_000));
}
