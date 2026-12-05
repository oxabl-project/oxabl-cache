//! OIDC: an ID token leaves the process only if it was issued to the tenant's audience or the
//! client id the repository pins: `aud` holds it, and `azp` names it when `aud` has several
//! members or `azp` is present.

use std::io::Write;

use oxabl_cache_client::{Cache, Credentials, IdTokenError, Mode, OpenError, SecretString};
use oxabl_cache_e2e::workdir::TestDir;

use crate::support::driver;
use crate::support::issuer::{Issuer, jwt, jwt_with};
use crate::support::world::World;
use serde_json::{Value, json};

fn audience(world: &World) -> String {
    format!("oxabl-cache:{}", world.tenant)
}

fn github_env(world: &World, issuer: &Issuer, state: &TestDir) -> Vec<(String, String)> {
    vec![
        ("OXABL_CACHE_IDENTITY".into(), world.ci.identity.clone()),
        ("XDG_STATE_HOME".into(), state.path().display().to_string()),
        ("ACTIONS_ID_TOKEN_REQUEST_URL".into(), issuer.url()),
        (
            "ACTIONS_ID_TOKEN_REQUEST_TOKEN".into(),
            "runner-secret".into(),
        ),
    ]
}

fn exchanges(world: &World) -> Vec<String> {
    world
        .proxy
        .seen()
        .into_iter()
        .filter(|s| s.path == "/v1/auth/oidc")
        .map(|s| String::from_utf8_lossy(&s.body).into_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_github_job_asks_for_the_tenants_audience_and_exchanges_the_token() {
    let world = World::start().await;
    world.proxy.oidc_session(Some(world.ci.token.clone()));
    let issuer = Issuer::start(None).await;
    let state = TestDir::new("state").expect("directory");
    let answer = driver::open(world.repo(), github_env(&world, &issuer, &state)).await;
    assert_eq!(answer["open"], "ok", "{answer}");

    let asked = issuer.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].audience.as_deref(),
        Some(audience(&world).as_str())
    );
    assert_eq!(
        asked[0].authorization.as_deref(),
        Some("Bearer runner-secret")
    );
    assert!(
        asked[0].query.contains("api-version=2"),
        "the job's own query is kept"
    );
    let sent = exchanges(&world);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains(&world.tenant) && sent[0].contains(&jwt(&audience(&world))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_for_another_audience_is_never_sent_whatever_the_source() {
    let world = World::start().await;
    world.proxy.oidc_session(Some(world.ci.token.clone()));
    let state = TestDir::new("state").expect("directory");

    let hostile = Issuer::start(Some("sts.amazonaws.com".into())).await;
    let answer = driver::open(world.repo(), github_env(&world, &hostile, &state)).await;
    let error = answer["open_error"]
        .as_str()
        .unwrap_or_else(|| panic!("{answer}"));
    assert!(error.contains("AudienceMismatch"), "{error}");

    let wrong = jwt("sts.amazonaws.com");
    let gitlab = vec![
        ("OXABL_CACHE_IDENTITY".to_owned(), world.ci.identity.clone()),
        (
            "XDG_STATE_HOME".to_owned(),
            state.path().display().to_string(),
        ),
        ("OXABL_CACHE_ID_TOKEN".to_owned(), wrong.clone()),
    ];
    let answer = driver::open(world.repo(), gitlab).await;
    assert!(
        answer["open_error"]
            .as_str()
            .unwrap_or_default()
            .contains("AudienceMismatch"),
        "{answer}"
    );

    let explicit = Cache::open(
        world
            .config(&world.ci, Mode::Ci, state.path())
            .with_credentials(Credentials::OidcIdToken(SecretString::from(wrong.clone()))),
    )
    .await
    .err()
    .expect("refused");
    assert_eq!(explicit, OpenError::IdToken(IdTokenError::AudienceMismatch));

    assert!(
        world
            .proxy
            .seen()
            .iter()
            .all(|s| !String::from_utf8_lossy(&s.body).contains(&wrong)
                && s.authorization
                    .as_deref()
                    .is_none_or(|a| !a.contains(&wrong))),
        "the proxy never saw the token"
    );
    assert!(exchanges(&world).is_empty(), "no exchange was attempted");

    let good = vec![
        ("OXABL_CACHE_IDENTITY".to_owned(), world.ci.identity.clone()),
        (
            "XDG_STATE_HOME".to_owned(),
            state.path().display().to_string(),
        ),
        ("OXABL_CACHE_ID_TOKEN".to_owned(), jwt(&audience(&world))),
    ];
    assert_eq!(driver::open(world.repo(), good).await["open"], "ok");
    assert_eq!(exchanges(&world).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_audience_array_leaves_the_process_only_when_azp_names_the_audience() {
    let world = World::start().await;
    world.proxy.oidc_session(Some(world.ci.token.clone()));
    let ours = audience(&world);
    let project = json!([ours, "other-app-of-the-project", "project-id"]);
    let cases = [
        (
            "an aud array, azp naming the audience",
            project.clone(),
            json!(ours),
            true,
        ),
        ("the audience alone", json!(ours), Value::Null, true),
        (
            "the audience alone, azp naming it",
            json!(ours),
            json!(ours),
            true,
        ),
        (
            "an aud array without azp",
            project.clone(),
            Value::Null,
            false,
        ),
        (
            "an azp naming the audience, which aud does not hold",
            json!(["other-app-of-the-project", "project-id"]),
            json!(ours),
            false,
        ),
        (
            "an aud array, azp naming another application of the project",
            project,
            json!("other-app-of-the-project"),
            false,
        ),
        (
            "the audience alone, azp naming another client",
            json!(ours),
            json!("other-app-of-the-project"),
            false,
        ),
        ("an aud that is a number", json!(7), Value::Null, false),
        (
            "an aud array with a member that is not a string",
            json!([ours, 7]),
            json!(ours),
            false,
        ),
    ];
    for (what, aud, azp, sent) in cases {
        let token = jwt_with(aud, azp);
        let state = TestDir::new("state").expect("directory");
        let before = exchanges(&world).len();
        let opened = Cache::open(
            world
                .config(&world.ci, Mode::Ci, state.path())
                .with_credentials(Credentials::OidcIdToken(SecretString::from(token))),
        )
        .await;
        if sent {
            assert!(opened.is_ok(), "{what}: {:?}", opened.err());
            assert_eq!(exchanges(&world).len(), before + 1, "{what}");
        } else {
            assert_eq!(
                opened.err(),
                Some(OpenError::IdToken(IdTokenError::AudienceMismatch)),
                "{what}"
            );
            assert_eq!(exchanges(&world).len(), before, "{what}: nothing was sent");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_audience_never_comes_from_the_server_and_a_401_renews_the_session() {
    let world = World::start().await;
    world.proxy.oidc_session(Some(world.ci.token.clone()));
    let state = TestDir::new("state").expect("directory");
    let token = jwt(&audience(&world));
    let cache = Cache::open(
        world
            .config(&world.ci, Mode::Ci, state.path())
            .with_credentials(Credentials::OidcIdToken(SecretString::from(token.clone()))),
    )
    .await
    .expect("open");
    assert_eq!(exchanges(&world).len(), 1);

    world.proxy.unauthorized_once();
    let probed = cache.probe(&[crate::support::fixture::key(1)]).await;
    assert!(
        probed.is_ok(),
        "the 401 was answered by a new session: {probed:?}"
    );
    let sent = exchanges(&world);
    assert_eq!(sent.len(), 2, "the session was renewed once");
    assert!(
        sent.iter()
            .all(|body| body.contains(&token) && !body.contains("someone-else")),
        "the audience of a renewal is still the tenant's, whatever the 401 said"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_in_the_environment_wins_and_the_issuer_is_not_asked() {
    let world = World::start().await;
    let issuer = Issuer::start(None).await;
    let state = TestDir::new("state").expect("directory");
    let mut env = github_env(&world, &issuer, &state);
    env.push(("OXABL_CACHE_TOKEN".into(), world.ci.token.clone()));
    let answer = driver::open(world.repo(), env).await;
    assert_eq!(answer["open"], "ok", "{answer}");
    assert!(issuer.asked().is_empty());
    assert!(exchanges(&world).is_empty());
}

const GUID: &str = "3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f";
const OTHER_GUID: &str = "7b1e9a20-55c3-4d8e-a1f4-0c9d8e7f6a5b";

fn pin_client_id(world: &World, client_id: &str) {
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(world.repo().join(".oxabl/cache.toml"))
        .expect("cache.toml");
    write!(
        file,
        "\n[login]\nissuer = \"https://login.example.test\"\nclient_id = \"{client_id}\"\n"
    )
    .expect("append");
}

fn token_env(world: &World, state: &TestDir, token: String) -> Vec<(String, String)> {
    vec![
        ("OXABL_CACHE_IDENTITY".to_owned(), world.ci.identity.clone()),
        (
            "XDG_STATE_HOME".to_owned(),
            state.path().display().to_string(),
        ),
        ("OXABL_CACHE_ID_TOKEN".to_owned(), token),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_for_the_pinned_client_id_is_sent_and_one_for_any_other_is_not() {
    let world = World::start().await;
    world.proxy.oidc_session(Some(world.ci.token.clone()));
    let state = TestDir::new("state").expect("directory");

    let before = driver::open(world.repo(), token_env(&world, &state, jwt(GUID))).await;
    assert!(
        before["open_error"]
            .as_str()
            .unwrap_or_default()
            .contains("AudienceMismatch"),
        "no client id is pinned yet: {before}"
    );

    pin_client_id(&world, GUID);
    let pinned = driver::open(world.repo(), token_env(&world, &state, jwt(GUID))).await;
    assert_eq!(pinned["open"], "ok", "{pinned}");
    assert_eq!(exchanges(&world).len(), 1);

    let other = driver::open(world.repo(), token_env(&world, &state, jwt(OTHER_GUID))).await;
    assert!(
        other["open_error"]
            .as_str()
            .unwrap_or_default()
            .contains("AudienceMismatch"),
        "{other}"
    );
    let workload = driver::open(
        world.repo(),
        token_env(&world, &state, jwt(&audience(&world))),
    )
    .await;
    assert_eq!(
        workload["open"], "ok",
        "the tenant's own audience still works: {workload}"
    );
    assert_eq!(
        exchanges(&world).len(),
        2,
        "the other client id's token never left"
    );
    assert!(
        world
            .proxy
            .seen()
            .iter()
            .all(|s| !String::from_utf8_lossy(&s.body).contains(&jwt(OTHER_GUID))),
        "the proxy never saw it"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_github_job_still_asks_for_the_tenants_audience_when_a_client_id_is_pinned() {
    let world = World::start().await;
    world.proxy.oidc_session(Some(world.ci.token.clone()));
    pin_client_id(&world, GUID);
    let issuer = Issuer::start(None).await;
    let state = TestDir::new("state").expect("directory");
    let answer = driver::open(world.repo(), github_env(&world, &issuer, &state)).await;
    assert_eq!(answer["open"], "ok", "{answer}");
    assert_eq!(
        issuer.asked()[0].audience.as_deref(),
        Some(audience(&world).as_str()),
        "a workload issuer mints for oxabl-cache:<tenant>, whatever the sign-in client id"
    );
}
