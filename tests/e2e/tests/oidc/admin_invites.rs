//! Administrator invitations: a tenant administrator invites a person, who redeems the
//! invitation once with a fresh ID token of the tenant's sign-in. A refused redemption
//! leaves the invitation as it was. Every new administrator is audited.

use crate::support::{ADDRESSES, Env, error_code, key, token_of};
use oxabl_cache_e2e::cache_server::Reply;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::{faketime, netns, workdir::TestDir};
use serde_json::{Value, json};
use std::sync::Arc;

const PEOPLE: &str = "https://idp.test/people";
const CLIENT_ID: &str = "0oa-acme-dashboard";
const HOUR_SECS: i64 = 60 * 60;

/// A tenant whose people sign in at `PEOPLE` with `CLIENT_ID`, restricted to the
/// `acme.example` organization.
struct Invites {
    env: Env,
    signing: Arc<SigningKey>,
}

impl Invites {
    async fn start() -> Self {
        Self::on(Env::start().await).await
    }

    async fn on(env: Env) -> Self {
        let signing = key(Alg::Es256, "people-1");
        env.idp.publish("/people", vec![signing.clone()]);
        let registered = env.register(PEOPLE, "custom", &["sub"]).await;
        assert_eq!(registered.status, 201, "{}", registered.body);
        let invites = Self { env, signing };
        let body = json!({
            "issuer": PEOPLE,
            "client_id": CLIENT_ID,
            "id_token": invites.person("setup", 0),
            "required_claim": {"claim": "hd", "value": "acme.example"},
        });
        let set = invites
            .env
            .admin("PUT", "/v1/tenant/sign-in", Some(&body))
            .await;
        assert_eq!(set.status, 204, "{}", set.body);
        invites
    }

    /// A fresh token of `subject` in the organization, issued `shift` seconds from now.
    fn person(&self, subject: &str, shift: i64) -> String {
        self.token(subject, CLIENT_ID, json!({"hd": "acme.example"}), shift)
    }

    fn token(&self, subject: &str, audience: &str, extra: Value, shift: i64) -> String {
        let mut claims = tokens::generic(PEOPLE, audience, subject);
        let object = claims.as_object_mut().expect("object");
        let issued = tokens::now() + shift;
        object.insert("iat".into(), json!(issued));
        object.insert("nbf".into(), json!(issued));
        object.insert("exp".into(), json!(issued + 600));
        object.insert("jti".into(), json!(oxabl_cache_e2e::random::hex(16)));
        object.extend(extra.as_object().expect("object").clone());
        tokens::sign(&self.signing, &claims)
    }

    async fn create(&self, token: &str, body: Value) -> Reply {
        self.env
            .server
            .api(token, "POST", "/v1/tenant/admin-invites", Some(&body))
            .await
    }

    /// A new invitation of the tenant administrator, as its text.
    async fn invite(&self) -> String {
        let created = self.create(&self.env.tenant.admin, json!({})).await;
        assert_eq!(created.status, 201, "{}", created.body);
        created.json()["invite"]
            .as_str()
            .expect("invite")
            .to_owned()
    }

    async fn redeem(&self, tenant: &str, invite: &str, id_token: &str) -> Reply {
        self.env
            .server
            .api(
                "",
                "POST",
                "/v1/auth/admin-invite",
                Some(&json!({"tenant": tenant, "invite": invite, "id_token": id_token})),
            )
            .await
    }

    async fn pending(&self) -> Vec<Value> {
        let listed = self
            .env
            .admin("GET", "/v1/tenant/admin-invites", None)
            .await;
        assert_eq!(listed.status, 200, "{}", listed.body);
        listed.json()["invites"]
            .as_array()
            .expect("invites")
            .clone()
    }

    /// The `admin_bound` audit lines of the server log.
    fn audit_lines(&self) -> Vec<Value> {
        self.env
            .server
            .log()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["event"] == "admin_bound")
            .collect()
    }

    async fn tenant_admins(&self) -> Vec<String> {
        let grants = self.env.admin("GET", "/v1/tenant/grants", None).await;
        assert_eq!(grants.status, 200, "{}", grants.body);
        grants.json()["grants"]
            .as_array()
            .expect("grants")
            .iter()
            .filter(|grant| grant["cache"].is_null() && grant["scopes"] == json!(["tenant:admin"]))
            .map(|grant| grant["principal"].as_str().expect("principal").to_owned())
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_invited_person_becomes_a_tenant_admin_once_and_is_audited() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let invites = Invites::start().await;
    let env = &invites.env;
    let member = env
        .admin(
            "POST",
            "/v1/tenant/tokens",
            Some(&json!({"name": "member", "scopes": ["read"], "caches": [env.tenant.cache]})),
        )
        .await;
    assert_eq!(member.status, 201, "{}", member.body);
    let member = token_of(&member);
    let refused = invites.create(&member, json!({})).await;
    assert_eq!(
        (refused.status, error_code(&refused).as_str()),
        (403, "forbidden"),
        "a member cannot invite: {}",
        refused.body
    );
    let listed = env
        .server
        .api(&member, "GET", "/v1/tenant/admin-invites", None)
        .await;
    assert_eq!(listed.status, 403, "nor list: {}", listed.body);

    for hours in [0, 169] {
        let out = invites
            .create(&env.tenant.admin, json!({"expires_in_hours": hours}))
            .await;
        assert_eq!(out.status, 400, "{hours} hours: {}", out.body);
    }
    let longest = invites
        .create(&env.tenant.admin, json!({"expires_in_hours": 168}))
        .await;
    assert_eq!(longest.status, 201, "{}", longest.body);
    let longest = longest.json();
    assert_eq!(
        longest["expires_at"].as_i64().expect("expires_at")
            - longest["created_at"].as_i64().expect("created_at"),
        168 * HOUR_SECS
    );
    let created = invites.create(&env.tenant.admin, json!({})).await;
    assert_eq!(created.status, 201, "{}", created.body);
    let created = created.json();
    assert_eq!(
        created["expires_at"].as_i64().expect("expires_at")
            - created["created_at"].as_i64().expect("created_at"),
        24 * HOUR_SECS,
        "24 hours by default"
    );
    let text = created["invite"].as_str().expect("invite").to_owned();
    assert!(text.starts_with("oxi_"), "{text}");
    let secret = text.rsplit('_').next().expect("secret").to_owned();
    let pending = invites.pending().await;
    assert_eq!(pending.len(), 2);
    assert!(
        pending.iter().all(|invite| invite.get("invite").is_none()),
        "the text is shown once"
    );
    let listed = env.admin("GET", "/v1/tenant/admin-invites", None).await;
    assert!(!listed.body.contains(&secret), "{}", listed.body);

    let before = invites.tenant_admins().await;
    let redeemed = invites
        .redeem(&env.tenant.id, &text, &invites.person("nora", 0))
        .await;
    assert_eq!(redeemed.status, 201, "{}", redeemed.body);
    let principal = redeemed.json()["principal"]
        .as_str()
        .expect("principal")
        .to_owned();
    let session = env.exchange(&invites.person("nora", 0)).await;
    assert_eq!(session.status, 200, "{}", session.body);
    assert_eq!(
        session.json()["grants"],
        json!([{"cache": null, "scopes": ["tenant:admin"]}]),
        "the invitee signs in as a tenant administrator"
    );

    let again = invites
        .redeem(&env.tenant.id, &text, &invites.person("nora", 0))
        .await;
    assert_eq!(
        again.status, 403,
        "an invitation is used once: {}",
        again.body
    );
    let other = invites
        .redeem(&env.tenant.id, &text, &invites.person("oscar", 0))
        .await;
    assert_eq!(other.status, 403, "{}", other.body);
    let stranger = env.exchange(&invites.person("oscar", 0)).await;
    assert_eq!(stranger.status, 401, "{}", stranger.body);
    assert_eq!(
        invites.pending().await.len(),
        1,
        "the used invitation is gone"
    );

    let mut after = invites.tenant_admins().await;
    after.retain(|admin| !before.contains(admin));
    assert_eq!(after, vec![principal.clone()], "one tenant:admin is bound");
    let audits = invites.audit_lines();
    assert_eq!(audits.len(), 1, "{audits:?}");
    assert_eq!(audits[0]["via"], "invite");
    assert_eq!(audits[0]["tenant"], env.tenant.id.as_str());
    assert_eq!(audits[0]["principal"], principal.as_str());
    assert_eq!(audits[0]["invite"], created["id"]);
    assert!(!env.server.log().contains(&secret), "no secret in the log");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_redemption_leaves_the_invitation_unused() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let invites = Invites::start().await;
    let env = &invites.env;
    let tenant = env.tenant.id.clone();
    let text = invites.invite().await;

    let mut tampered = text.clone();
    let last = tampered.pop().expect("a character");
    tampered.push(if last == '0' { '1' } else { '0' });
    let globex = env.server.tenant("globex").await;
    let other_pair = globex_sign_in(&invites, &globex.admin).await;
    let unpublished = key(Alg::Es256, "people-1");
    let other_issuer = {
        let other = key(Alg::Es256, "other-1");
        env.idp.publish("/other", vec![other.clone()]);
        let mut claims = tokens::generic("https://idp.test/other", CLIENT_ID, "nora");
        claims["hd"] = json!("acme.example");
        claims["jti"] = json!(oxabl_cache_e2e::random::hex(16));
        tokens::sign(&other, &claims)
    };
    let mut forged = tokens::generic(PEOPLE, CLIENT_ID, "nora");
    forged["hd"] = json!("acme.example");
    let user = env
        .admin(
            "POST",
            "/v1/tenant/users",
            Some(&json!({"issuer": PEOPLE, "subject": "gina", "label": "gina"})),
        )
        .await;
    assert_eq!(user.status, 201, "{}", user.body);
    let gina = user.json()["id"].as_str().expect("id").to_owned();
    let disabled = env
        .admin("DELETE", &format!("/v1/tenant/users/{gina}"), None)
        .await;
    assert_eq!(disabled.status, 204, "{}", disabled.body);
    let used = invites.person("nora", 0);
    let spent = invites.invite().await;
    let first = invites.redeem(&tenant, &spent, &used).await;
    assert_eq!(first.status, 201, "{}", first.body);

    let attempts = [
        (
            "a malformed invitation",
            tenant.clone(),
            "oxi_nope".to_owned(),
            invites.person("nora", 0),
        ),
        (
            "a wrong secret",
            tenant.clone(),
            tampered,
            invites.person("nora", 0),
        ),
        (
            "another tenant",
            globex.id.clone(),
            text.clone(),
            other_pair,
        ),
        (
            "a token for another client id",
            tenant.clone(),
            text.clone(),
            invites.token("nora", "0oa-other", json!({"hd": "acme.example"}), 0),
        ),
        (
            "a token of another issuer",
            tenant.clone(),
            text.clone(),
            other_issuer,
        ),
        (
            "a token signed with an unpublished key",
            tenant.clone(),
            text.clone(),
            tokens::sign(&unpublished, &forged),
        ),
        (
            "a token 11 minutes old",
            tenant.clone(),
            text.clone(),
            invites.person("nora", -11 * 60),
        ),
        (
            "a token without the required claim",
            tenant.clone(),
            text.clone(),
            invites.token("nora", CLIENT_ID, json!({"hd": "globex.example"}), 0),
        ),
        ("a token used before", tenant.clone(), text.clone(), used),
        (
            "a disabled user",
            tenant.clone(),
            text.clone(),
            invites.person("gina", 0),
        ),
    ];
    for (why, tenant, invite, id_token) in attempts {
        let refused = invites.redeem(&tenant, &invite, &id_token).await;
        assert_eq!(refused.status, 403, "{why}: {}", refused.body);
        assert_eq!(
            invites.pending().await.len(),
            1,
            "{why} leaves the invitation"
        );
    }
    assert!(
        !invites.tenant_admins().await.contains(&gina),
        "the disabled user stays as they were"
    );
    let redeemed = invites
        .redeem(&tenant, &text, &invites.person("nora-2", 0))
        .await;
    assert_eq!(
        redeemed.status, 201,
        "the invitation is still unused: {}",
        redeemed.body
    );

    let revoked = invites.invite().await;
    let listed = invites.pending().await;
    let id = listed[0]["id"].as_str().expect("id").to_owned();
    let gone = env
        .admin("DELETE", &format!("/v1/tenant/admin-invites/{id}"), None)
        .await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    let twice = env
        .admin("DELETE", &format!("/v1/tenant/admin-invites/{id}"), None)
        .await;
    assert_eq!(twice.status, 404, "{}", twice.body);
    let refused = invites
        .redeem(&tenant, &revoked, &invites.person("pat", 0))
        .await;
    assert_eq!(
        refused.status, 403,
        "a revoked invitation: {}",
        refused.body
    );
}

/// Gives a second tenant its own sign-in pair at `PEOPLE`, and returns a fresh token for
/// it: only the tenant of the invitation then tells the two apart.
async fn globex_sign_in(invites: &Invites, admin: &str) -> String {
    let server = &invites.env.server;
    let registered = server
        .api(
            admin,
            "POST",
            "/v1/tenant/oidc/issuers",
            Some(&json!({"issuer": PEOPLE, "shape": "custom", "id_claims": ["sub"]})),
        )
        .await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    let proof = invites.token("setup", "0oa-globex", json!({}), 0);
    let body = json!({"issuer": PEOPLE, "client_id": "0oa-globex", "id_token": proof});
    let set = server
        .api(admin, "PUT", "/v1/tenant/sign-in", Some(&body))
        .await;
    assert_eq!(set.status, 204, "{}", set.body);
    invites.token("nora", "0oa-globex", json!({}), 0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_invitation_is_refused() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let clock = TestDir::new("clock").expect("clock dir");
    let offset = clock.path().join("offset");
    faketime::set_offset(&offset, "+0");
    let env = Env::with_environment("", &faketime::adjustable(&offset)).await;
    let invites = Invites::on(env).await;
    let tenant = invites.env.tenant.id.clone();
    let created = invites
        .create(&invites.env.tenant.admin, json!({"expires_in_hours": 1}))
        .await;
    assert_eq!(created.status, 201, "{}", created.body);
    let text = created.json()["invite"]
        .as_str()
        .expect("invite")
        .to_owned();

    let shift = HOUR_SECS + 1;
    faketime::set_offset(&offset, &format!("+{shift}"));
    let expired = invites
        .redeem(&tenant, &text, &invites.person("nora", shift))
        .await;
    assert_eq!(
        expired.status, 403,
        "an expired invitation: {}",
        expired.body
    );
    let fresh = invites.invite().await;
    let redeemed = invites
        .redeem(&tenant, &fresh, &invites.person("nora", shift))
        .await;
    assert_eq!(
        redeemed.status, 201,
        "a fresh invitation with a token of that time: {}",
        redeemed.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tenant_holds_at_most_sixteen_pending_invitations() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let invites = Invites::start().await;
    for _ in 0..16 {
        invites.invite().await;
    }
    let seventeenth = invites.create(&invites.env.tenant.admin, json!({})).await;
    assert_eq!(
        seventeenth.status, 400,
        "the 17th pending invitation: {}",
        seventeenth.body
    );
    let first = invites.pending().await[0]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let revoked = invites
        .env
        .admin("DELETE", &format!("/v1/tenant/admin-invites/{first}"), None)
        .await;
    assert_eq!(revoked.status, 204, "{}", revoked.body);
    let room = invites.create(&invites.env.tenant.admin, json!({})).await;
    assert_eq!(room.status, 201, "a revocation makes room: {}", room.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_promotion_to_tenant_admin_is_audited_once() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let invites = Invites::start().await;
    let env = &invites.env;
    let user = env
        .admin(
            "POST",
            "/v1/tenant/users",
            Some(&json!({"issuer": PEOPLE, "subject": "hank", "label": "hank"})),
        )
        .await;
    assert_eq!(user.status, 201, "{}", user.body);
    let hank = user.json()["id"].as_str().expect("id").to_owned();
    let grant = |scopes: Value, cache: Value| {
        let body = json!({"principal": hank, "cache": cache, "scopes": scopes});
        async move { env.admin("PUT", "/v1/tenant/grants", Some(&body)).await }
    };
    let read = grant(json!(["read"]), json!(env.tenant.cache)).await;
    assert_eq!(read.status, 204, "{}", read.body);
    assert!(
        invites.audit_lines().is_empty(),
        "a cache grant is no promotion"
    );
    for _ in 0..2 {
        let promoted = grant(json!(["tenant:admin"]), Value::Null).await;
        assert_eq!(promoted.status, 204, "{}", promoted.body);
    }
    let audits = invites.audit_lines();
    assert_eq!(audits.len(), 1, "{audits:?}");
    assert_eq!(audits[0]["via"], "promotion");
    assert_eq!(audits[0]["principal"], hank.as_str());
    assert!(
        audits[0]["by"]
            .as_str()
            .is_some_and(|by| by.starts_with("p_"))
    );
}
