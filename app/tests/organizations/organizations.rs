//! Making an organization, finding one's organizations, and the 404 of everyone outside one.

use std::collections::HashSet;

use app::models::{AuditEntry, Invitation, Membership, Organization, Role};
use laravel::http::Method;
use laravel::model::create;
use laravel::testing::prelude::*;

use crate::support::{Team, account, hosted, organization, unverified_account};

#[laravel::test(app = hosted)]
async fn a_verified_account_makes_an_organization_and_is_its_owner(app: Application) {
    let ada = account("ada@example.test").await;

    let made = app
        .post("/orgs")
        .acting_as(&ada)
        .form([("name", "  Example Works  ")])
        .await;

    let organization = Organization::first_where(Organization::name.eq("Example Works"))
        .await
        .expect("a query")
        .expect("the organization");
    made.assert_redirect_to(organization.path());
    assert!(Organization::is_public_id(&organization.public_id));
    assert_eq!(organization.tenant_id, None);
    let membership = Membership::first_where(Membership::organization_id.eq(organization.id))
        .await
        .expect("a query")
        .expect("a membership");
    assert_eq!((membership.user_id, membership.role), (ada.id, Role::Owner));
    let entry = AuditEntry::first_where(AuditEntry::organization_id.eq(organization.id))
        .await
        .expect("a query")
        .expect("an audit entry");
    assert_eq!(
        (entry.action.as_str(), entry.actor_id),
        ("organization.created", Some(ada.id))
    );

    app.get(organization.path())
        .acting_as(&ada)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Organization")
        .equals("organization.name", "Example Works")
        .equals("organization.has_tenant", false)
        .equals("role", "owner")
        .equals("can.manage_members", true);
}

#[laravel::test(app = hosted)]
async fn an_organization_needs_a_name(app: Application) {
    let ada = account("ada@example.test").await;

    for name in ["", "   "] {
        app.post("/orgs")
            .acting_as(&ada)
            .from("/orgs/create")
            .form([("name", name)])
            .await
            .assert_redirect_back_with_errors(&["name"]);
    }
    app.assert_database_empty("organizations").await;
}

const LONGEST: &str = "a234567890123456789012345678901234567890123456789012345678901234";

/// The cache server's tests run the same table on the name of a tenant.
#[laravel::test(app = hosted)]
async fn an_organization_name_is_letters_digits_and_a_little_punctuation(app: Application) {
    let ada = account("ada@example.test").await;
    let too_long = format!("{LONGEST}x");
    let refused = [
        too_long.as_str(),
        "Acme  Inc",
        ".acme",
        "-acme",
        "_acme",
        "&acme",
        "'acme",
        "Acme\tInc",
        "Acme\nInc",
        "Ac\u{0}me",
        "Acme\u{7f}x",
        "Müller GmbH",
        "Acme\u{a0}Inc",
        "Acme (Canada)",
        "acme/ci",
        "acme\\ci",
        "<b>",
        "a;b",
        "a:b",
    ];
    assert_eq!(LONGEST.len(), 64);
    for name in refused {
        let refusal = app
            .post("/orgs")
            .acting_as(&ada)
            .from("/orgs/create")
            .form([("name", name)])
            .await;
        refusal.assert_redirect_back_with_errors(&["name"]);
        let message = refusal
            .session("errors.default.name.0")
            .and_then(|value| value.as_str());
        assert_eq!(message, Some(Organization::NAME_RULE), "{name:?}");
    }
    app.assert_database_empty("organizations").await;

    let accepted = [
        "Acme",
        "Acme Inc.",
        "Smith & Sons, Ltd.",
        "O'Brien-Lee",
        "acme_ci",
        "o_11yhcqdfck9s9s89m0jkjq4bc9",
        "7",
        LONGEST,
    ];
    for name in accepted {
        let made = app.post("/orgs").acting_as(&ada).form([("name", name)]).await;
        let organization = Organization::first_where(Organization::name.eq(name))
            .await
            .expect("a query")
            .unwrap_or_else(|| panic!("{name:?} is refused"));
        made.assert_redirect_to(organization.path());
    }
}

#[laravel::test(app = hosted)]
async fn an_organization_with_a_name_the_rule_refuses_keeps_it(app: Application) {
    let ada = account("ada@example.test").await;
    let old = organization(&ada, "Müller (Zürich) / old").await;

    app.get(old.path())
        .acting_as(&ada)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Organization")
        .equals("organization.name", "Müller (Zürich) / old");
    app.get("/orgs").acting_as(&ada).await.assert_redirect_to(old.path());
}

#[laravel::test(app = hosted)]
async fn an_unverified_account_or_a_guest_makes_none(app: Application) {
    let ada = unverified_account("ada@example.test").await;

    app.post("/orgs")
        .acting_as(&ada)
        .form([("name", "Example Works")])
        .await
        .assert_redirect_to("/verify-email");
    app.post("/orgs")
        .form([("name", "Example Works")])
        .await
        .assert_redirect_to("/log-in");
    app.get("/orgs").await.assert_redirect_to("/log-in");
    app.assert_database_empty("organizations").await;
}

#[laravel::test(app = hosted)]
async fn a_person_in_one_organization_goes_straight_to_it_and_in_several_picks_one(app: Application) {
    let ada = account("ada@example.test").await;
    app.get("/orgs")
        .acting_as(&ada)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Organizations")
        .equals("organizations", json!([]));

    let first = organization(&ada, "Example Works").await;
    app.get("/orgs").acting_as(&ada).await.assert_redirect_to(first.path());

    let second = organization(&ada, "Another Example").await;
    app.get("/orgs")
        .acting_as(&ada)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Organizations")
        .equals(
            "organizations",
            json!([
                {"id": second.public_id, "name": "Another Example", "role": "owner", "has_tenant": false},
                {"id": first.public_id, "name": "Example Works", "role": "owner", "has_tenant": false},
            ]),
        );
    app.get("/account")
        .acting_as(&ada)
        .await
        .assert_inertia()
        .has_count("organizations", 2);
}

/// Every route of an organization, with its method, for one that exists.
async fn every_route(team: &Team) -> Vec<(Method, String)> {
    let membership = team.membership(Role::Member).await;
    let invitation = create!(Invitation {
        organization_id: team.organization.id,
        email: "new@example.test",
        role: Role::Member,
        token_hash: Invitation::hash("a-token-for-the-route-list-only-aaaaaaaaaaa"),
        expires_at: Invitation::expiry_from_now(),
        sent_at: laravel::now(),
    })
    .await
    .expect("an invitation");
    let cache = "c_1xj5c3jtx4p3p5bbc9b91pfreh";

    [
        (Method::GET, String::new()),
        (Method::GET, "/members".to_owned()),
        (Method::PUT, format!("/members/{}", membership.id)),
        (Method::DELETE, format!("/members/{}", membership.id)),
        (Method::GET, "/invitations".to_owned()),
        (Method::POST, "/invitations".to_owned()),
        (Method::DELETE, format!("/invitations/{}", invitation.id)),
        (Method::POST, format!("/invitations/{}/resend", invitation.id)),
        (Method::GET, "/audit-log".to_owned()),
        (Method::GET, "/identity-provider".to_owned()),
        (Method::DELETE, "/identity-provider".to_owned()),
        (Method::POST, "/identity-provider/pair".to_owned()),
        (Method::POST, "/identity-provider/start".to_owned()),
        (Method::POST, "/identity-provider/token".to_owned()),
        (Method::POST, "/identity-provider/tenant".to_owned()),
        (Method::GET, "/sign-in".to_owned()),
        (Method::POST, "/sign-in/start".to_owned()),
        (Method::GET, "/sign-in/callback".to_owned()),
        (Method::POST, "/sign-in/callback".to_owned()),
        (Method::DELETE, "/session".to_owned()),
        (Method::GET, "/caches".to_owned()),
        (Method::GET, format!("/caches/{cache}")),
        (Method::GET, format!("/caches/{cache}/owner/join-requests")),
        (
            Method::POST,
            format!("/caches/{cache}/owner/join-requests/j_4bc94zd22x0b304ksd4pxjm1z4/state"),
        ),
        (Method::GET, format!("/caches/{cache}/owner/roster")),
        (Method::PUT, format!("/caches/{cache}/owner/roster")),
        (Method::GET, format!("/caches/{cache}/owner/vault")),
        (Method::PUT, format!("/caches/{cache}/owner/vault")),
        (Method::POST, format!("/caches/{cache}/owner/owner-keys")),
        (Method::GET, "/settings/sign-in".to_owned()),
        (Method::PUT, "/settings/sign-in".to_owned()),
        (Method::DELETE, "/settings/sign-in".to_owned()),
        (Method::POST, "/settings/sign-in/proof".to_owned()),
        (Method::DELETE, "/settings/sign-in/proof".to_owned()),
        (Method::POST, "/settings/sign-in/proof/token".to_owned()),
        (Method::POST, "/settings/sign-in/access-policies".to_owned()),
        (Method::DELETE, "/settings/sign-in/access-policies/a-policy".to_owned()),
    ]
    .into_iter()
    .map(|(method, path)| (method, team.path(&path)))
    .collect()
}

#[laravel::test(app = hosted)]
async fn someone_outside_an_organization_gets_404_on_every_route_of_it(app: Application) {
    let team = Team::new().await;
    let outsider = account("outsider@example.test").await;
    organization(&outsider, "Their Own").await;

    for (method, path) in every_route(&team).await {
        for accept in ["text/html", "application/json"] {
            let response = app
                .request(method.clone(), &path)
                .acting_as(&outsider)
                .header("accept", accept)
                .await;
            assert_eq!(response.status(), 404, "{method} {path} ({accept})");
            response.assert_dont_see(&team.organization.name);
        }
    }
    // A member gets past the organization on the same routes.
    let home = app.get(team.path("")).acting_as(&team.member).await;
    home.assert_ok();
}

#[laravel::test(app = hosted)]
async fn an_address_that_names_no_organization_is_404(app: Application) {
    let ada = account("ada@example.test").await;
    for path in [
        "/orgs/o_0463bctw7qh3sd4vszjadgbdg3",
        "/orgs/o_0463bctw7qh3sd4vszjadgbdg3/members",
        "/orgs/not-an-id",
        "/orgs/O_0463BCTW7QH3SD4VSZJADGBDG3",
    ] {
        app.get(path).acting_as(&ada).await.assert_status(404);
    }
}

#[laravel::test]
async fn public_ids_are_random_and_valid_tenant_names() {
    let ids: HashSet<String> = (0..2_000).map(|_| Organization::new_public_id()).collect();

    assert_eq!(ids.len(), 2_000);
    for id in &ids {
        // The server's rule for a tenant name: not empty, and unique.
        assert!(Organization::is_public_id(id), "{id}");
        assert_eq!(id.len(), 28);
        assert!(
            id.bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        );
    }
}
