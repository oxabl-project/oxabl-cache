//! A signed-in reader's device files a join request bound to the sign-in by the
//! token's nonce, and an owner's client lists and decides it.

use crate::support::{ADDRESSES, Env, key, token_of};
use oxabl_cache_e2e::idp::keys::Alg;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use serde_json::{Value, json};

const ISSUER: &str = "https://idp.test/people";
pub(crate) const DEVICE: &str = "oxabl-cache-member-1qwertyuiopasdfghjklzxcvbnm0123456789";
const OTHER_DEVICE: &str = "oxabl-cache-member-1zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";

/// The documented nonce: hex BLAKE3 of the domain, the cache id's 16 bytes and the descriptor.
pub(crate) fn nonce(cache: &str, descriptor: &str) -> String {
    let body = cache.strip_prefix("c_").expect("a cache id");
    let bytes = base32_decode(body);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"oxabl-cache v1 join");
    hasher.update(&bytes);
    hasher.update(descriptor.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// Ids spell their bytes as one big-endian number in lowercase Crockford base32, so the
/// leading bits past a whole byte are padding.
fn base32_decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let bits: Vec<u8> = text
        .bytes()
        .flat_map(|c| {
            let value = ALPHABET.iter().position(|a| *a == c).expect("base32");
            (0..5).rev().map(move |shift| ((value >> shift) & 1) as u8)
        })
        .collect();
    let pad = bits.len() % 8;
    bits[pad..]
        .chunks(8)
        .map(|byte| byte.iter().fold(0u8, |acc, bit| (acc << 1) | bit))
        .collect()
}

pub(crate) struct Joining {
    pub(crate) env: Env,
    signing: std::sync::Arc<oxabl_cache_e2e::idp::keys::SigningKey>,
    owner: String,
}

impl Joining {
    async fn start() -> Self {
        Self::on(Env::start().await).await
    }

    /// The readers' issuer and policy, and an owner token, on `env`.
    pub(crate) async fn on(env: Env) -> Self {
        let signing = key(Alg::Es256, "people-1");
        env.idp.publish("/people", vec![signing.clone()]);
        assert_eq!(env.register(ISSUER, "custom", &["sub"]).await.status, 201);
        let policy = env
            .admin(
                "POST",
                "/v1/tenant/access-policies",
                Some(&json!({
                    "name": "readers", "issuer": ISSUER, "claim": "groups",
                    "value": "/oxabl-readers",
                    "grants": [{"cache": env.tenant.cache, "scopes": ["read"]}],
                })),
            )
            .await;
        assert_eq!(policy.status, 201, "{}", policy.body);
        let owner = env
            .admin(
                "POST",
                "/v1/tenant/tokens",
                Some(&json!({
                    "name": "owner", "scopes": ["read", "cache:admin"],
                    "caches": [env.tenant.cache],
                })),
            )
            .await;
        assert_eq!(owner.status, 201, "{}", owner.body);
        let owner = token_of(&owner);
        Self {
            env,
            signing,
            owner,
        }
    }

    pub(crate) fn id_token(&self, subject: &str, nonce: Option<&str>) -> String {
        let mut claims = tokens::generic(ISSUER, &self.env.tenant.audience(), subject);
        let object = claims.as_object_mut().expect("object");
        object.insert("groups".into(), json!(["/oxabl-readers"]));
        object.insert("preferred_username".into(), json!(subject));
        if let Some(nonce) = nonce {
            object.insert("nonce".into(), json!(nonce));
        }
        tokens::sign(&self.signing, &claims)
    }

    pub(crate) async fn session(&self, subject: &str) -> String {
        let reply = self.env.exchange(&self.id_token(subject, None)).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        token_of(&reply)
    }

    pub(crate) async fn file(
        &self,
        session: &str,
        descriptor: &str,
        id_token: &str,
    ) -> oxabl_cache_e2e::cache_server::Reply {
        self.env
            .server
            .api(
                session,
                "POST",
                &format!("/v1/caches/{}/join-requests", self.env.tenant.cache),
                Some(&json!({"descriptor": descriptor, "id_token": id_token})),
            )
            .await
    }

    async fn pending(&self) -> Vec<Value> {
        let reply = self
            .env
            .server
            .api(
                &self.owner,
                "GET",
                &format!("/v1/caches/{}/join-requests", self.env.tenant.cache),
                None,
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()["requests"]
            .as_array()
            .expect("requests")
            .clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_files_a_bound_request_and_an_owner_decides_it_once() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let world = Joining::start().await;
    let cache = world.env.tenant.cache.clone();
    let session = world.session("alice").await;
    let bound = world.id_token("alice", Some(&nonce(&cache, DEVICE)));

    let filed = world.file(&session, DEVICE, &bound).await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let id = filed.json()["id"].as_str().expect("id").to_owned();
    let pending = world.pending().await;
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(pending[0]["id"], id.as_str());
    assert_eq!(pending[0]["label"], "alice");
    assert_eq!(pending[0]["descriptor"], DEVICE);
    assert_eq!(
        pending[0]["id_token"],
        bound.as_str(),
        "the owner's client gets the token to verify"
    );

    let as_reader = world
        .env
        .server
        .api(
            &session,
            "GET",
            &format!("/v1/caches/{cache}/join-requests"),
            None,
        )
        .await;
    assert_eq!(as_reader.status, 403, "a reader cannot see the requests");

    let decide = |state: &'static str| {
        let (server, owner, path) = (
            &world.env.server,
            world.owner.clone(),
            format!("/v1/caches/{cache}/join-requests/{id}/state"),
        );
        async move {
            server
                .api(&owner, "POST", &path, Some(&json!({"state": state})))
                .await
        }
    };
    assert_eq!(decide("approved").await.status, 204);
    assert_eq!(decide("rejected").await.status, 409, "a decision is final");
    assert!(world.pending().await.is_empty());
    let approved = world
        .env
        .server
        .api(
            &world.owner,
            "GET",
            &format!("/v1/caches/{cache}/join-requests?state=approved"),
            None,
        )
        .await;
    assert_eq!(approved.json()["requests"][0]["id"], id.as_str());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_the_sign_in_does_not_bind_is_refused() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let world = Joining::start().await;
    let cache = world.env.tenant.cache.clone();
    let session = world.session("alice").await;

    let unbound = world.id_token("alice", None);
    assert_eq!(
        world.file(&session, DEVICE, &unbound).await.status,
        400,
        "no nonce"
    );
    let other = world.id_token("alice", Some(&nonce(&cache, OTHER_DEVICE)));
    assert_eq!(
        world.file(&session, DEVICE, &other).await.status,
        400,
        "a nonce bound to another descriptor"
    );
    let bob = world.id_token("bob", Some(&nonce(&cache, DEVICE)));
    assert_eq!(
        world.file(&session, DEVICE, &bob).await.status,
        403,
        "a token of another person"
    );
    let forged = world.id_token("alice", Some(&nonce(&cache, DEVICE)));
    let forged = format!("{}x", &forged[..forged.len() - 1]);
    assert_eq!(
        world.file(&session, DEVICE, &forged).await.status,
        401,
        "a bad signature"
    );
    assert_eq!(
        world
            .file(&session, "not-a-descriptor", &unbound)
            .await
            .status,
        400
    );
    assert!(world.pending().await.is_empty(), "nothing was filed");

    let bound = world.id_token("alice", Some(&nonce(&cache, DEVICE)));
    assert_eq!(world.file(&session, DEVICE, &bound).await.status, 201);
    let again = world.id_token("alice", Some(&nonce(&cache, OTHER_DEVICE)));
    assert_eq!(world.file(&session, OTHER_DEVICE, &again).await.status, 201);
    let pending = world.pending().await;
    assert_eq!(
        pending.len(),
        1,
        "a new request replaces the person's pending one"
    );
    assert_eq!(pending[0]["descriptor"], OTHER_DEVICE);
}
