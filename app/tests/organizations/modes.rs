//! Organizations exist only in the hosted service, and there the member's cache pages are only an
//! organization's.

use laravel::http::Method;
use laravel::testing::prelude::*;

use crate::support::{Team, hosted, self_hosted};

const ORG: &str = "o_0463bctw7qh3sd4vszjadgbdg3";

/// Every path this task adds, with an organization's id in it.
fn new_paths() -> Vec<String> {
    let mut paths: Vec<String> = [
        "/orgs",
        "/orgs/create",
        "/invitation",
        "/invitations/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "/hooks/stripe",
    ]
    .map(str::to_owned)
    .to_vec();
    for path in [
        "",
        "/members",
        "/members/1",
        "/invitations",
        "/invitations/1",
        "/invitations/1/resend",
        "/audit-log",
        "/notices",
        "/deletion",
        "/billing",
        "/billing/plan",
        "/billing/portal",
        "/identity-provider",
        "/identity-provider/pair",
        "/identity-provider/start",
        "/identity-provider/token",
        "/identity-provider/tenant",
    ]
    .into_iter()
    .chain(MEMBER_PATHS)
    {
        paths.push(format!("/orgs/{ORG}{path}"));
    }

    paths
}

/// The member's cache pages, at the root self-hosted and under an organization in the hosted
/// service.
const MEMBER_PATHS: [&str; 16] = [
    "/sign-in",
    "/sign-in/start",
    "/sign-in/callback",
    "/session",
    "/caches",
    "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh",
    "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh/owner/join-requests",
    "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh/owner/join-requests/j_4bc94zd22x0b304ksd4pxjm1z4/state",
    "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh/owner/roster",
    "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh/owner/vault",
    "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh/owner/owner-keys",
    "/settings/sign-in",
    "/settings/sign-in/proof",
    "/settings/sign-in/proof/token",
    "/settings/sign-in/access-policies/a-policy",
    "/settings/sign-in/clients/device",
];

#[laravel::test(app = self_hosted)]
async fn self_hosted_every_organization_path_is_the_404_fallback(app: Application) {
    for path in new_paths() {
        for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE] {
            let response = app.request(method.clone(), &path).await;
            assert_eq!(response.status(), 404, "{method} {path}");
        }
    }
}

#[laravel::test(app = self_hosted)]
async fn self_hosted_the_member_pages_stay_at_the_root(app: Application) {
    app.get("/caches").await.assert_redirect_to("/sign-in");
    app.get("/settings/sign-in").await.assert_redirect_to("/sign-in");
}

#[laravel::test(app = hosted)]
async fn hosted_the_root_has_no_member_page(app: Application) {
    let team = Team::new().await;
    for path in MEMBER_PATHS {
        for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE] {
            let response = app.request(method.clone(), path).acting_as(&team.member).await;
            assert_eq!(response.status(), 404, "{method} {path}");
        }
    }
}

#[laravel::test(app = hosted)]
async fn hosted_the_member_pages_are_each_organizations(app: Application) {
    let team = Team::new().await;

    app.get(team.path("/caches"))
        .acting_as(&team.member)
        .await
        .assert_redirect_to(team.path("/sign-in"));
    app.get(team.path("/settings/sign-in"))
        .acting_as(&team.member)
        .await
        .assert_redirect_to(team.path("/sign-in"));
}
