//! Every request of the client names it: `oxabl-cache/<version> (<program>; +<home page>)`, so
//! that an edge's bot rules and an operator reading logs can tell it from a stray script.
//! The header covers the server, the object store behind presigned URLs and the token issuer.

use oxabl_cache_client::{
    Config, Credentials, JoinRequestState, Mode, SecretString, TenantAdmin, list_join_requests, me,
    round_trip,
};
use oxabl_cache_e2e::workdir::TestDir;

use crate::support::driver;
use crate::support::fixture;
use crate::support::issuer::Issuer;
use crate::support::world::World;

fn expected(program: &str) -> String {
    format!(
        "oxabl-cache/{} ({program}; +https://github.com/oxabl-project/oxabl-cache)",
        env!("CARGO_PKG_VERSION")
    )
}

fn assert_all_carry(world: &World, program: &str, needles: &[&str]) {
    let seen = world.proxy.seen();
    assert!(!seen.is_empty(), "the proxy saw nothing");
    for request in &seen {
        assert_eq!(
            request.user_agent.as_deref(),
            Some(expected(program).as_str()),
            "{} {}",
            request.method,
            request.path
        );
    }
    for needle in needles {
        assert!(
            seen.iter().any(|r| r.path.contains(needle)),
            "no request to {needle} was seen: {:?}",
            seen.iter().map(|r| &r.path).collect::<Vec<_>>()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_store_and_a_fetch_send_the_header_to_the_server_and_to_the_object_store() {
    let world = World::start().await;
    let ci = world.machine(&world.ci, Mode::Ci).await;
    let sets = fixture::sets(&ci.workspace(), 3, "agent");
    ci.store(&sets).await;
    let dev = world.machine(&world.dev, Mode::Developer).await;
    let outcomes = dev.fetch(&sets).await;
    assert_eq!(outcomes.len(), 3);

    let seen = world.proxy.seen();
    assert!(
        seen.iter()
            .any(|r| r.method == "PUT" && r.path.contains("/objects/")),
        "a pack was written through its presigned URL"
    );
    assert!(
        seen.iter()
            .any(|r| r.method == "GET" && r.path.contains("/objects/")),
        "a pack was read through its presigned URL"
    );
    assert_all_carry(&world, "client", &["/lookup", "/commit", "/roster"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_caller_names_itself_with_a_program_and_the_name_is_made_safe() {
    let world = World::start().await;
    let ci = world
        .open_tuned(&world.ci, Mode::Ci, |config| config.with_program("my-tool"))
        .await;
    let sets = fixture::sets(&ci.workspace(), 1, "named");
    ci.store(&sets).await;
    assert_all_carry(&world, "my-tool", &["/objects/"]);

    let hostile = World::start().await;
    let machine = hostile
        .open_tuned(&hostile.ci, Mode::Ci, |config| {
            config.with_program("a b;(c)\r\nX-Injected: 1")
        })
        .await;
    drop(machine);
    assert_all_carry(&hostile, "abcX-Injected1", &["/roster"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_calls_that_open_no_cache_send_it_too() {
    let world = World::start().await;
    let state = TestDir::new("state").expect("directory");
    let config = Config::from_repo(world.repo())
        .expect("config")
        .with_credentials(Credentials::Token(SecretString::from(
            world.cache_admin.clone(),
        )))
        .with_state_dir(state.path().to_path_buf());
    me(&config).await.expect("me");
    round_trip(&config, 2).await.expect("round trip");
    list_join_requests(&config, JoinRequestState::Pending)
        .await
        .expect("join requests");
    TenantAdmin::open(&config, SecretString::from(world.tenant_admin.clone()))
        .await
        .expect("tenant admin");
    assert_all_carry(
        &world,
        "client",
        &["/v1/me", "/v1/health", "/join-requests"],
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_token_request_to_a_ci_issuer_sends_it() {
    let world = World::start().await;
    world.proxy.oidc_session(Some(world.ci.token.clone()));
    let issuer = Issuer::start(None).await;
    let state = TestDir::new("state").expect("directory");
    let env = vec![
        ("OXABL_CACHE_IDENTITY".into(), world.ci.identity.clone()),
        ("XDG_STATE_HOME".into(), state.path().display().to_string()),
        ("ACTIONS_ID_TOKEN_REQUEST_URL".into(), issuer.url()),
        (
            "ACTIONS_ID_TOKEN_REQUEST_TOKEN".into(),
            "runner-secret".into(),
        ),
    ];
    let answer = driver::open(world.repo(), env).await;
    assert_eq!(answer["open"], "ok", "{answer}");
    let asked = issuer.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].user_agent.as_deref(),
        Some(expected("client").as_str())
    );
    assert_all_carry(&world, "client", &["/v1/auth/oidc"]);
}
