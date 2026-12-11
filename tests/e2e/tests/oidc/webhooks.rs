//! Customer webhooks: a cache administrator adds an https URL and gets its secret once; each
//! join request of the cache then reaches each of its webhooks once, signed with that
//! webhook's own secret, with no event sink configured. Deliveries are retried, survive a
//! restart, never follow a redirect or reach a private address, stop when the webhook, its
//! cache or its tenant is deleted, and a webhook failing for three days is disabled. A slow
//! receiver holds up only its own webhook.

use crate::join::{DEVICE, nonce};
use crate::support::{ADDRESSES, Env, PRIVATE, key, token_of};
use oxabl_cache_e2e::cache_server::Reply as Answer;
use oxabl_cache_e2e::fake_dns::FakeDns;
use oxabl_cache_e2e::faketime;
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::receiver::{Delivery, Receiver, Reply};
use oxabl_cache_e2e::workdir::TestDir;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ISSUER: &str = "https://idp.test/people";
/// The receiver every webhook but the slow one posts to.
const HOOKS: &str = "10.99.0.20";
/// A second receiver: slow, or the target of a redirect.
const OTHER: &str = "10.99.0.22";
/// A name of the receiver at [`HOOKS`].
const HOOKS_NAME: &str = "hooks.test";
/// A name that resolves to an address no webhook may reach.
const INSIDE_NAME: &str = "inside.test";
/// Long enough for a 5 s delivery tick, a backoff and a retry or two.
const DELIVERY: Duration = Duration::from_secs(45);
/// Longer than one delivery tick: what has not arrived by then was not sent.
const QUIET: Duration = Duration::from_secs(8);
const KINDS: [&str; 3] = ["join_request.created", "quota.warning", "quota.full"];

fn addresses() -> Vec<&'static str> {
    ADDRESSES.iter().copied().chain([HOOKS, OTHER]).collect()
}

/// A tenant with two caches, a reader policy on both, an owner token with `cache:admin`
/// on both, and a receiver at [`HOOKS`]; webhooks may reach [`HOOKS`] and [`OTHER`] only.
struct Hooked {
    env: Env,
    ca: TestCa,
    receiver: Receiver,
    signing: Arc<SigningKey>,
    owner: String,
    caches: [String; 2],
    clock: std::path::PathBuf,
    _dns: FakeDns,
    _dir: TestDir,
}

impl Hooked {
    async fn start() -> Self {
        Self::start_with("").await
    }

    /// `extra` is added to the configuration after the `[webhooks]` section.
    async fn start_with(extra: &str) -> Self {
        let ca = TestCa::new();
        let dir = TestDir::new("hooks").expect("hooks dir");
        let ca_file = dir.path().join("ca.pem");
        std::fs::write(&ca_file, ca.pem()).expect("CA file");
        let clock = dir.path().join("clock");
        faketime::set_offset(&clock, "+0");
        let dns = FakeDns::start("127.0.0.1:0".parse().expect("address")).await;
        dns.set(HOOKS_NAME, HOOKS);
        dns.set(INSIDE_NAME, PRIVATE);
        let receiver = Receiver::start(
            format!("{HOOKS}:443").parse().expect("address"),
            &ca,
            &[HOOKS, HOOKS_NAME],
        );
        let section = format!(
            "\n[webhooks]\nallowed_private_ranges = [\"{HOOKS}/32\", \"{OTHER}/32\"]\n\
             dns_servers = [\"{}\"]\nextra_ca_file = \"{}\"\n{extra}\n",
            dns.addr,
            ca_file.display()
        );
        let env = Env::with_environment(&section, &faketime::adjustable(&clock)).await;
        let signing = key(Alg::Es256, "people-1");
        env.idp.publish("/people", vec![signing.clone()]);
        assert_eq!(env.register(ISSUER, "custom", &["sub"]).await.status, 201);
        let other = env
            .admin(
                "POST",
                "/v1/tenant/caches",
                Some(&json!({"display_name": "other", "owner_keys": ["07".repeat(32)]})),
            )
            .await;
        assert_eq!(other.status, 201, "{}", other.body);
        let caches = [
            env.tenant.cache.clone(),
            other.json()["id"].as_str().expect("cache").to_owned(),
        ];
        let policy = env
            .admin(
                "POST",
                "/v1/tenant/access-policies",
                Some(&json!({
                    "name": "readers", "issuer": ISSUER, "claim": "groups",
                    "value": "/oxabl-readers",
                    "grants": [{"cache": caches[0], "scopes": ["read"]},
                               {"cache": caches[1], "scopes": ["read"]}],
                })),
            )
            .await;
        assert_eq!(policy.status, 201, "{}", policy.body);
        let owner = env
            .admin(
                "POST",
                "/v1/tenant/tokens",
                Some(&json!({
                    "name": "owner", "scopes": ["read", "cache:admin"], "caches": caches,
                })),
            )
            .await;
        assert_eq!(owner.status, 201, "{}", owner.body);
        Self {
            owner: token_of(&owner),
            env,
            ca,
            receiver,
            signing,
            caches,
            clock,
            _dns: dns,
            _dir: dir,
        }
    }

    fn id_token(&self, subject: &str, nonce: Option<&str>) -> String {
        let mut claims = tokens::generic(ISSUER, &self.env.tenant.audience(), subject);
        let object = claims.as_object_mut().expect("object");
        object.insert("groups".into(), json!(["/oxabl-readers"]));
        object.insert("preferred_username".into(), json!(subject));
        if let Some(nonce) = nonce {
            object.insert("nonce".into(), json!(nonce));
        }
        tokens::sign(&self.signing, &claims)
    }

    async fn session(&self, subject: &str) -> String {
        let reply = self.env.exchange(&self.id_token(subject, None)).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        token_of(&reply)
    }

    /// `subject` signs in and files a join request for `cache`; returns the request id.
    async fn join(&self, cache: &str, subject: &str) -> String {
        let session = self.session(subject).await;
        let bound = self.id_token(subject, Some(&nonce(cache, DEVICE)));
        let filed = self
            .env
            .server
            .api(
                &session,
                "POST",
                &format!("/v1/caches/{cache}/join-requests"),
                Some(&json!({"descriptor": DEVICE, "id_token": bound})),
            )
            .await;
        assert_eq!(filed.status, 201, "{}", filed.body);
        filed.json()["id"].as_str().expect("id").to_owned()
    }

    async fn hooks_call(
        &self,
        token: &str,
        method: &str,
        cache: &str,
        body: Option<&Value>,
    ) -> Answer {
        self.env
            .server
            .api(token, method, &format!("/v1/caches/{cache}/webhooks"), body)
            .await
    }

    async fn add(&self, cache: &str, body: Value) -> Answer {
        self.hooks_call(&self.owner, "POST", cache, Some(&body))
            .await
    }

    /// Adds a webhook that must be accepted; returns its id and secret.
    async fn added(&self, cache: &str, body: Value) -> (String, String) {
        let added = self.add(cache, body).await;
        assert_eq!(added.status, 201, "{}", added.body);
        let text = |key: &str| added.json()[key].as_str().expect(key).to_owned();
        (text("id"), text("secret"))
    }

    async fn listed(&self, cache: &str) -> Vec<Value> {
        let listed = self.hooks_call(&self.owner, "GET", cache, None).await;
        assert_eq!(listed.status, 200, "{}", listed.body);
        listed.json()["webhooks"]
            .as_array()
            .expect("webhooks")
            .clone()
    }

    async fn listed_one(&self, cache: &str, id: &str) -> Value {
        self.listed(cache)
            .await
            .into_iter()
            .find(|hook| hook["id"] == id)
            .unwrap_or_else(|| panic!("webhook {id} is listed"))
    }

    async fn delete(&self, cache: &str, id: &str) -> u16 {
        self.env
            .server
            .api(
                &self.owner,
                "DELETE",
                &format!("/v1/caches/{cache}/webhooks/{id}"),
                None,
            )
            .await
            .status
    }

    async fn outcome(&self, outcome: &str) -> f64 {
        self.env
            .server
            .metric(&format!(
                "oxabl_cache_webhook_deliveries_total{{outcome=\"{outcome}\"}}"
            ))
            .await
            .unwrap_or(0.0)
    }

    /// Waits up to [`DELIVERY`] until `condition` holds of the server.
    async fn until<F, Fut>(&self, condition: F) -> bool
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        let started = Instant::now();
        while started.elapsed() < DELIVERY {
            if condition().await {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        condition().await
    }

    async fn pending(&self) -> f64 {
        self.env
            .server
            .metric("oxabl_cache_webhook_deliveries_pending")
            .await
            .unwrap_or(-1.0)
    }
}

fn on_path<'a>(deliveries: &'a [Delivery], path: &str) -> Vec<&'a Delivery> {
    deliveries
        .iter()
        .filter(|delivery| delivery.path == path)
        .collect()
}

fn accepted_on(receiver: &Receiver, path: &str) -> Vec<Value> {
    receiver
        .deliveries()
        .iter()
        .filter(|delivery| delivery.path == path && delivery.status == 200)
        .flat_map(Delivery::events)
        .collect()
}

fn ids(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| event["id"].as_str().expect("an event id").to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_a_cache_admin_adds_a_webhook_and_its_secret_shows_once() {
    if !netns::enter(&addresses()) {
        return;
    }
    let world = Hooked::start().await;
    let cache = &world.caches[0];
    let reader = world.session("alice").await;
    let url = json!({"url": format!("https://{HOOKS}/hooks/a?key=in-the-query")});
    assert_eq!(
        world.hooks_call(&reader, "GET", cache, None).await.status,
        403,
        "a reader cannot list webhooks"
    );
    assert_eq!(
        world
            .hooks_call(&reader, "POST", cache, Some(&url))
            .await
            .status,
        403,
        "a reader cannot add a webhook"
    );
    let other_cache_only = world
        .env
        .admin(
            "POST",
            "/v1/tenant/tokens",
            Some(&json!({"name": "o2", "scopes": ["read", "cache:admin"],
                         "caches": [world.caches[1]]})),
        )
        .await;
    let other_admin = token_of(&other_cache_only);
    assert_eq!(
        world
            .hooks_call(&other_admin, "POST", cache, Some(&url))
            .await
            .status,
        403,
        "cache:admin on another cache is not enough"
    );

    let added = world.add(cache, url.clone()).await;
    assert_eq!(added.status, 201, "{}", added.body);
    let hook = added.json();
    let secret = hook["secret"].as_str().expect("a secret").to_owned();
    assert!(
        secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()),
        "256 bits as hex: {secret}"
    );
    assert_eq!(hook["url"], url["url"]);
    assert_eq!(hook["host"], HOOKS);
    assert_eq!(hook["events"], json!(KINDS), "every kind by default");
    assert!(hook["id"].as_str().is_some_and(|id| id.starts_with("w_")));
    assert_eq!(hook["failures"], 0);
    assert_eq!(hook["disabled_at"], Value::Null);

    let listed = world.hooks_call(&world.owner, "GET", cache, None).await;
    assert_eq!(listed.status, 200);
    assert!(
        !listed.body.contains(&secret),
        "the secret shows only once: {}",
        listed.body
    );
    assert!(
        !listed.body.contains("in-the-query") && !listed.body.contains("/hooks/a"),
        "a listing shows the host only: {}",
        listed.body
    );
    let entries = world.listed(cache).await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["host"], HOOKS);
    assert_eq!(entries[0]["id"], hook["id"]);
    assert!(entries[0].get("secret").is_none() && entries[0].get("url").is_none());
    assert!(
        world.listed(&world.caches[1]).await.is_empty(),
        "each cache has its own webhooks"
    );

    let refused = [
        format!("http://{HOOKS}/hooks"),
        format!("https://{PRIVATE}/hooks"),
        "https://127.0.0.1/hooks".to_owned(),
        "https://169.254.169.254/latest".to_owned(),
        "https://[::1]/hooks".to_owned(),
        format!("https://{HOOKS}:8443/hooks"),
        format!("https://user:pass@{HOOKS}/hooks"),
        "not a url".to_owned(),
    ];
    for bad in &refused {
        let reply = world.add(cache, json!({"url": bad})).await;
        assert_eq!(reply.status, 400, "{bad} is refused at add: {}", reply.body);
        assert!(
            !reply.body.contains("pass@"),
            "a refusal never quotes the URL"
        );
    }
    let wrong_kind = world
        .add(
            cache,
            json!({"url": url["url"], "events": ["tenant.suspended"]}),
        )
        .await;
    assert_eq!(wrong_kind.status, 400, "a webhook hears of its cache only");
    let none = world
        .add(cache, json!({"url": url["url"], "events": []}))
        .await;
    assert_eq!(none.status, 400, "a webhook hears of something");
    assert_eq!(
        world.listed(cache).await.len(),
        1,
        "no refused webhook was stored"
    );

    for n in 1..10 {
        world
            .added(cache, json!({"url": format!("https://{HOOKS}/hooks/{n}")}))
            .await;
    }
    let eleventh = world
        .add(cache, json!({"url": format!("https://{HOOKS}/hooks/11")}))
        .await;
    assert_eq!(eleventh.status, 400, "a cache holds at most 10 webhooks");

    let id = hook["id"].as_str().expect("id");
    assert_eq!(world.delete(cache, id).await, 204);
    assert_eq!(
        world.delete(cache, id).await,
        404,
        "a deleted webhook is gone"
    );
    assert_eq!(world.listed(cache).await.len(), 9);
    assert_eq!(world.env.decoy_connections(), 0);
    assert!(
        !world.env.server.log().contains(&secret),
        "the secret reached the log"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_join_request_reaches_each_webhook_once_signed_with_its_own_secret() {
    if !netns::enter(&addresses()) {
        return;
    }
    let world = Hooked::start().await;
    let cache = &world.caches[0];
    let (a, secret_a) = world
        .added(cache, json!({"url": format!("https://{HOOKS}/hooks/a")}))
        .await;
    let (b, secret_b) = world
        .added(
            cache,
            json!({"url": format!("https://{HOOKS_NAME}/hooks/b"),
                   "events": ["join_request.created"]}),
        )
        .await;
    world
        .added(
            cache,
            json!({"url": format!("https://{HOOKS}/hooks/quota"), "events": ["quota.full"]}),
        )
        .await;
    world
        .added(
            &world.caches[1],
            json!({"url": format!("https://{HOOKS}/hooks/other-cache")}),
        )
        .await;
    let session = world.session("alice").await;
    let bound = world.id_token("alice", Some(&nonce(cache, DEVICE)));
    let filed = world
        .env
        .server
        .api(
            &session,
            "POST",
            &format!("/v1/caches/{cache}/join-requests"),
            Some(&json!({"descriptor": DEVICE, "id_token": bound})),
        )
        .await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let request = filed.json()["id"].as_str().expect("id").to_owned();

    let receiver = &world.receiver;
    assert!(
        receiver
            .settle(DELIVERY, |r| {
                let all = r.deliveries();
                !on_path(&all, "/hooks/a").is_empty() && !on_path(&all, "/hooks/b").is_empty()
            })
            .await,
        "the request reaches both webhooks: {:?}",
        receiver.deliveries()
    );
    tokio::time::sleep(QUIET).await;
    let all = receiver.deliveries();
    let (to_a, to_b) = (on_path(&all, "/hooks/a"), on_path(&all, "/hooks/b"));
    assert_eq!((to_a.len(), to_b.len()), (1, 1), "once each: {all:?}");
    assert_eq!(all.len(), 2, "no other webhook heard of it: {all:?}");
    assert!(to_a[0].signed_by(&secret_a), "a is signed with a's secret");
    assert!(!to_a[0].signed_by(&secret_b), "not with b's");
    assert!(to_b[0].signed_by(&secret_b), "b is signed with b's secret");
    assert!(!to_b[0].signed_by(&secret_a), "not with a's");
    for delivery in [to_a[0], to_b[0]] {
        assert_eq!(delivery.method, "POST");
        assert_eq!(delivery.header("content-type"), Some("application/json"));
        let events = delivery.events();
        assert_eq!(events.len(), 1, "one event per request");
        let event = &events[0];
        let mut keys: Vec<&str> = event
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["created_at", "data", "id", "kind"], "{event}");
        assert_eq!(event["kind"], "join_request.created");
        assert!(event["id"].as_str().is_some_and(|id| id.starts_with("e_")));
        assert_eq!(
            event["data"],
            json!({"cache": cache, "request": request, "label": "alice"}),
            "the cache, the request id and the label, nothing more"
        );
    }
    let body = |delivery: &Delivery| String::from_utf8_lossy(&delivery.body).into_owned();
    let bodies = body(to_a[0]) + &body(to_b[0]);
    for (what, secret) in [
        ("the session token", session.as_str()),
        ("the ID token", bound.as_str()),
        ("the descriptor", DEVICE),
        ("the owner token", world.owner.as_str()),
        ("the tenant admin token", world.env.tenant.admin.as_str()),
        ("the tenant", world.env.tenant.id.as_str()),
    ] {
        // A JWT is checked by its signature, a prefixed token by its secret after the last `_`.
        // A JWT is not split on `_`: base64url uses it, and a short piece matches by chance.
        let tail = match secret.rsplit_once('.') {
            Some((_, signature)) => signature,
            None => secret.rsplit('_').next().expect("part"),
        };
        assert!(
            tail.len() >= 20,
            "a part long enough to mean a leak: {tail}"
        );
        assert!(!bodies.contains(tail), "{what} reached a webhook");
    }
    let settled = || async {
        world.outcome("delivered").await == 2.0
            && world.listed_one(cache, &a).await["last_status"] == "delivered"
            && world.listed_one(cache, &b).await["last_status"] == "delivered"
    };
    assert!(world.until(settled).await, "both deliveries are recorded");
    assert_eq!(world.listed_one(cache, &a).await["failures"], 0);
    assert!(
        world
            .env
            .server
            .metric("oxabl_cache_events_pending")
            .await
            .is_none(),
        "no event sink is configured, and none was needed"
    );

    assert_eq!(world.delete(cache, &b).await, 204);
    world.join(cache, "bob").await;
    assert!(
        receiver
            .settle(DELIVERY, |r| on_path(&r.deliveries(), "/hooks/a").len()
                == 2)
            .await,
        "the next request reaches a"
    );
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        on_path(&receiver.deliveries(), "/hooks/b").len(),
        1,
        "a deleted webhook gets nothing more"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_delivery_is_retried_and_a_restart_delivers_the_rest_once_per_event() {
    if !netns::enter(&addresses()) {
        return;
    }
    let mut world = Hooked::start().await;
    let cache = world.caches[0].clone();
    let (hook, secret) = world
        .added(&cache, json!({"url": format!("https://{HOOKS}/hooks/a")}))
        .await;
    world.receiver.answer_next(vec![Reply::Status(500)]);
    world.join(&cache, "alice").await;
    assert!(
        world
            .receiver
            .settle(DELIVERY, |r| !accepted_on(r, "/hooks/a").is_empty())
            .await,
        "delivered once the receiver takes it"
    );
    let first = world.receiver.deliveries();
    let statuses: Vec<u16> = first.iter().map(|delivery| delivery.status).collect();
    assert_eq!(statuses, vec![500, 200], "one failure, then delivered");
    let sent: Vec<Vec<String>> = first.iter().map(|d| ids(&d.events())).collect();
    assert_eq!(sent[0], sent[1], "the retry carries the same event");
    assert!(first.iter().all(|delivery| delivery.signed_by(&secret)));
    let recorded = || async {
        world.outcome("status").await == 1.0
            && world.listed_one(&cache, &hook).await["last_status"] == "delivered"
    };
    assert!(
        world.until(recorded).await,
        "the failure and the delivery are counted"
    );

    world.receiver.answer(Reply::Status(500));
    world.join(&cache, "bob").await;
    world.join(&cache, "carol").await;
    let refused = || async {
        world.listed_one(&cache, &hook).await["failures"]
            .as_u64()
            .is_some_and(|failures| failures >= 1)
    };
    assert!(world.until(refused).await, "the backlog is refused");
    assert_eq!(
        world.listed_one(&cache, &hook).await["last_status"],
        "status"
    );
    world.env.server.restart();
    world.receiver.answer(Reply::Status(200));
    assert!(
        world
            .receiver
            .settle(DELIVERY, |r| accepted_on(r, "/hooks/a").len() >= 3)
            .await,
        "the backlog arrives after the restart: {:?}",
        world.receiver.deliveries()
    );
    tokio::time::sleep(QUIET).await;
    let mut accepted = ids(&accepted_on(&world.receiver, "/hooks/a"));
    accepted.sort();
    let mut unique = accepted.clone();
    unique.dedup();
    assert_eq!(accepted.len(), 3, "each event is taken once: {accepted:?}");
    assert_eq!(unique, accepted, "each event is taken once");
    let drained = || async { world.pending().await == 0.0 };
    assert!(world.until(drained).await, "nothing is left undelivered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_name_and_a_redirect_are_refused_at_send_and_never_followed() {
    if !netns::enter(&addresses()) {
        return;
    }
    let world = Hooked::start().await;
    let cache = &world.caches[0];
    let (inside, inside_secret) = world
        .added(
            cache,
            json!({"url": format!("https://{INSIDE_NAME}/hooks")}),
        )
        .await;
    world.join(cache, "alice").await;
    let refused =
        || async { world.listed_one(cache, &inside).await["last_status"] == "refused_address" };
    assert!(
        world.until(refused).await,
        "a name that resolves inside is refused"
    );
    assert!(world.outcome("refused_address").await >= 1.0);
    assert_eq!(
        world.env.decoy_connections(),
        0,
        "the private address is never called"
    );
    assert_eq!(world.delete(cache, &inside).await, 204);

    let landing = Receiver::start(
        format!("{OTHER}:443").parse().expect("address"),
        &world.ca,
        &[OTHER],
    );
    world
        .receiver
        .answer(Reply::Redirect(format!("https://{OTHER}/landing")));
    let (redirected, redirected_secret) = world
        .added(cache, json!({"url": format!("https://{HOOKS}/hooks/r")}))
        .await;
    world.join(cache, "bob").await;
    let seen = || async { world.listed_one(cache, &redirected).await["last_status"] == "redirect" };
    assert!(world.until(seen).await, "a redirect is a failure");
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        landing.connections(),
        0,
        "the redirect target, which webhooks may reach, is never called"
    );
    assert!(world.outcome("redirect").await >= 1.0);
    assert_eq!(world.outcome("delivered").await, 0.0);
    assert_eq!(world.env.decoy_connections(), 0);
    let log = world.env.server.log();
    assert!(
        log.contains("webhook_delivery_failed") && log.contains(&redirected),
        "each failure is logged with its webhook"
    );
    for leak in [
        INSIDE_NAME,
        "/hooks/r",
        inside_secret.as_str(),
        redirected_secret.as_str(),
    ] {
        assert!(
            !log.contains(leak),
            "a webhook's URL or secret reached the log: {leak}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_webhook_failing_for_three_days_is_disabled_until_enabled_again() {
    if !netns::enter(&addresses()) {
        return;
    }
    let world = Hooked::start().await;
    let cache = &world.caches[0];
    let (hook, _) = world
        .added(cache, json!({"url": format!("https://{HOOKS}/hooks/a")}))
        .await;
    world.receiver.answer(Reply::Status(500));
    world.join(cache, "alice").await;
    let failed = |at_least: u64| {
        let world = &world;
        let hook = hook.clone();
        move || {
            let hook = hook.clone();
            async move {
                world.listed_one(cache, &hook).await["failures"]
                    .as_u64()
                    .is_some_and(|failures| failures >= at_least)
            }
        }
    };
    assert!(world.until(failed(1)).await, "the first attempt fails");
    faketime::set_offset(&world.clock, "+2d");
    assert!(
        world.until(failed(2)).await,
        "it is tried again two days on"
    );
    let listed = world.listed_one(cache, &hook).await;
    assert_eq!(listed["disabled_at"], Value::Null, "two days is not enough");

    faketime::set_offset(&world.clock, "+73h");
    let disabled = || async { !world.listed_one(cache, &hook).await["disabled_at"].is_null() };
    assert!(
        world.until(disabled).await,
        "three days of failures disable it"
    );
    assert_eq!(
        world
            .env
            .server
            .metric("oxabl_cache_webhooks_disabled_total")
            .await,
        Some(1.0)
    );
    let drained = || async { world.pending().await == 0.0 };
    assert!(world.until(drained).await, "its deliveries are dropped");

    faketime::set_offset(&world.clock, "+0");
    world.receiver.answer(Reply::Status(200));
    let before = world.receiver.deliveries().len();
    world.join(cache, "bob").await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        world.receiver.deliveries().len(),
        before,
        "a disabled webhook hears of nothing"
    );

    let enabled = world
        .env
        .server
        .api(
            &world.owner,
            "PATCH",
            &format!("/v1/caches/{cache}/webhooks/{hook}"),
            Some(&json!({"enabled": true})),
        )
        .await;
    assert_eq!(enabled.status, 200, "{}", enabled.body);
    assert_eq!(enabled.json()["disabled_at"], Value::Null);
    assert_eq!(enabled.json()["failures"], 0);
    world.join(cache, "carol").await;
    assert!(
        world
            .receiver
            .settle(DELIVERY, |r| !accepted_on(r, "/hooks/a").is_empty())
            .await,
        "enabled again, it hears of the next request"
    );
    let reader = world.session("dave").await;
    let as_reader = world
        .env
        .server
        .api(
            &reader,
            "PATCH",
            &format!("/v1/caches/{cache}/webhooks/{hook}"),
            Some(&json!({"enabled": true})),
        )
        .await;
    assert_eq!(
        as_reader.status, 403,
        "only a cache admin enables a webhook"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_receiver_does_not_delay_another_cache() {
    if !netns::enter(&addresses()) {
        return;
    }
    let world = Hooked::start().await;
    let slow = Receiver::start(
        format!("{OTHER}:443").parse().expect("address"),
        &world.ca,
        &[OTHER],
    );
    slow.answer(Reply::Stall(Duration::from_secs(60)));
    world
        .added(
            &world.caches[0],
            json!({"url": format!("https://{OTHER}/hooks/slow")}),
        )
        .await;
    world
        .added(
            &world.caches[1],
            json!({"url": format!("https://{HOOKS}/hooks/fast")}),
        )
        .await;
    world.join(&world.caches[0], "alice").await;
    assert!(
        slow.settle(DELIVERY, |r| !r.deliveries().is_empty()).await,
        "the slow receiver gets its request"
    );
    let stalled = slow.deliveries()[0].at;
    world.join(&world.caches[1], "bob").await;
    assert!(
        world
            .receiver
            .settle(DELIVERY, |r| !accepted_on(r, "/hooks/fast").is_empty())
            .await,
        "the other cache's request arrives"
    );
    let fast = world.receiver.deliveries()[0].at;
    let after = fast.duration_since(stalled);
    assert!(
        after < Duration::from_secs(8),
        "the other cache's delivery waited {after:?} on the slow receiver"
    );
    let timed_out = || async { world.outcome("timeout").await >= 1.0 };
    assert!(
        world.until(timed_out).await,
        "the slow post is cut at its time limit"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_the_cache_or_the_tenant_removes_its_webhooks_and_their_deliveries() {
    if !netns::enter(&addresses()) {
        return;
    }
    let world = Hooked::start().await;
    let [first, second] = world.caches.clone();
    world.receiver.answer(Reply::Status(500));
    for (cache, path) in [(&first, "/hooks/first"), (&second, "/hooks/second")] {
        world
            .added(cache, json!({"url": format!("https://{HOOKS}{path}")}))
            .await;
    }
    world.join(&second, "alice").await;
    world.join(&first, "bob").await;
    let backlog = || async { world.pending().await == 2.0 };
    assert!(world.until(backlog).await, "two deliveries wait");

    let deleted = world
        .env
        .admin("DELETE", &format!("/v1/tenant/caches/{second}"), None)
        .await;
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    let one_left = || async { world.pending().await == 1.0 };
    assert!(
        world.until(one_left).await,
        "the deleted cache's delivery is gone"
    );
    assert_eq!(
        world
            .hooks_call(&world.owner, "GET", &second, None)
            .await
            .status,
        404
    );

    let tenant = world.env.tenant.id.clone();
    let gone = world
        .env
        .server
        .operator("DELETE", &format!("/admin/v1/tenants/{tenant}"), None)
        .await;
    assert_eq!(gone.status, 202, "{}", gone.body);
    let none_left = || async { world.pending().await == 0.0 };
    assert!(
        world.until(none_left).await,
        "the deleted tenant's delivery is gone"
    );
    world.receiver.answer(Reply::Status(200));
    tokio::time::sleep(QUIET).await;
    assert!(
        world
            .receiver
            .deliveries()
            .iter()
            .all(|delivery| delivery.status == 500),
        "nothing is delivered for a deleted cache or tenant"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_cache_tells_its_quota_webhook() {
    if !netns::enter(&addresses()) {
        return;
    }
    let world = Hooked::start_with("[gc]\ninterval = \"2s\"").await;
    let full = world
        .env
        .admin(
            "POST",
            "/v1/tenant/caches",
            Some(&json!({"display_name": "full", "hard_bytes": 72,
                         "owner_keys": ["07".repeat(32)]})),
        )
        .await;
    assert_eq!(full.status, 201, "{}", full.body);
    let full = full.json()["id"].as_str().expect("cache").to_owned();
    let token = world
        .env
        .admin(
            "POST",
            "/v1/tenant/tokens",
            Some(&json!({"name": "full-owner", "scopes": ["cache:admin"], "caches": [full]})),
        )
        .await;
    assert_eq!(token.status, 201, "{}", token.body);
    let writer = world
        .env
        .admin(
            "POST",
            "/v1/tenant/tokens",
            Some(&json!({"name": "full-writer", "scopes": ["write:trusted"], "caches": [full]})),
        )
        .await;
    assert_eq!(writer.status, 201, "{}", writer.body);
    let held = world
        .env
        .server
        .api(
            &token_of(&writer),
            "POST",
            &format!("/v1/caches/{full}/uploads"),
            Some(&json!({"namespace": "trusted", "packs": [{
                "client_ref": "0".repeat(32),
                "size": 72,
                "sha256": "A".repeat(43) + "=",
            }]})),
        )
        .await;
    assert_eq!(held.status, 200, "{}", held.body);
    assert_eq!(held.json()["packs"][0]["status"], "ok", "{}", held.body);
    let added = world
        .hooks_call(
            &token_of(&token),
            "POST",
            &full,
            Some(&json!({"url": format!("https://{HOOKS}/hooks/quota"),
                         "events": ["quota.full"]})),
        )
        .await;
    assert_eq!(added.status, 201, "{}", added.body);
    let secret = added.json()["secret"].as_str().expect("secret").to_owned();
    assert!(
        world
            .receiver
            .settle(DELIVERY, |r| !accepted_on(r, "/hooks/quota").is_empty())
            .await,
        "the full quota is told"
    );
    tokio::time::sleep(QUIET).await;
    let events = accepted_on(&world.receiver, "/hooks/quota");
    assert_eq!(events.len(), 1, "once per crossing: {events:?}");
    assert_eq!(events[0]["kind"], "quota.full");
    assert_eq!(
        events[0]["data"],
        json!({"cache": full, "used_bytes": 72, "quota_bytes": 72})
    );
    assert!(on_path(&world.receiver.deliveries(), "/hooks/quota")[0].signed_by(&secret));
}
