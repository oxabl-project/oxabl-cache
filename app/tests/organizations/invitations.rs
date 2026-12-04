//! Invitations by email: the mailed link, its single use, and every way it is refused.

use std::net::{IpAddr, Ipv4Addr};

use app::hosted::organizations::invitation_mail::InvitationMail;
use app::models::{Invitation, Membership, PENDING_INVITATIONS_MAX, Role, User};
use laravel::mail::{self, MailFake};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

use crate::support::{PASSWORD, Team, account, hosted, hosted_with_few_attempts, join, role_of, unverified_account};

const INVITED: &str = "grace@example.test";

async fn invite(app: &Application, team: &Team, by: &User, email: &str, role: Role) -> TestResponse {
    app.post(team.path("/invitations"))
        .acting_as(by)
        .form([("email", email), ("role", role.label())])
        .await
}

/// The token of the last invitation mailed to `email`, from the link in the mail.
fn mailed_token(mail: &MailFake, email: &str) -> String {
    let queued = mail.queued::<InvitationMail>();
    let last = queued
        .iter()
        .rev()
        .find(|queued| queued.has_to(email))
        .expect("an invitation mailed to the address");
    let url = &last.mailable().url;
    assert!(
        last.text().is_some_and(|text| text.contains(url.as_str())),
        "the link is in the mail"
    );
    let token = url
        .strip_prefix("http://localhost/invitations/")
        .expect("a link to /invitations/{token}")
        .to_owned();
    assert_eq!(token.len(), 43, "a token of 256 bits");

    token
}

/// Opens the link as `user` and returns the response that carries the session with its token.
async fn open_link(app: &Application, user: &User, token: &str) -> TestResponse {
    let opened = app.get(format!("/invitations/{token}")).acting_as(user).await;
    opened.assert_redirect_to("/invitation");

    opened
}

async fn page(app: &Application, user: &User, opened: &TestResponse) -> TestResponse {
    app.get("/invitation").acting_as(user).with_cookies_from(opened).await
}

async fn accept(app: &Application, user: &User, opened: &TestResponse) -> TestResponse {
    app.post("/invitation").acting_as(user).with_cookies_from(opened).await
}

#[laravel::test(app = hosted)]
async fn an_invitation_mails_a_link_whose_token_is_kept_only_as_a_hash(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;

    invite(&app, &team, &team.owner, "Grace@Example.test", Role::Admin)
        .await
        .assert_redirect_to(team.path("/invitations"));

    let token = mailed_token(&mail, INVITED);
    let invitation = Invitation::first_where(Invitation::email.eq(INVITED))
        .await
        .expect("a query")
        .expect("the invitation, by its lowercase email");
    assert_eq!(invitation.role, Role::Admin);
    assert_eq!(invitation.token_hash, Invitation::hash(&token));
    assert_ne!(invitation.token_hash, token);
    let days = invitation.expires_at.as_second() - invitation.sent_at.as_second();
    assert_eq!(days, 7 * 24 * 60 * 60);
    app.get(team.path("/invitations"))
        .acting_as(&team.owner)
        .await
        .assert_dont_see(&token)
        .assert_dont_see(&invitation.token_hash)
        .assert_inertia()
        .equals("invitations.0.email", INVITED);
}

#[laravel::test(app = hosted)]
async fn the_invited_account_accepts_once(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let grace = account("GRACE@example.test").await;
    invite(&app, &team, &team.admin, INVITED, Role::Billing).await;
    let token = mailed_token(&mail, INVITED);

    let opened = open_link(&app, &grace, &token).await;
    page(&app, &grace, &opened)
        .await
        .assert_ok()
        .assert_dont_see(&token)
        .assert_inertia()
        .component("Invitation")
        .equals("state", "ready")
        .equals("organization.name", "Example Works")
        .equals("role", "billing");
    accept(&app, &grace, &opened)
        .await
        .assert_redirect_to(team.organization.path())
        .assert_session_missing("invitation_token");
    assert_eq!(role_of(&team.organization, &grace).await, Some(Role::Billing));
    app.get(team.organization.path()).acting_as(&grace).await.assert_ok();

    // The same link again is refused, and makes no second membership.
    let again = open_link(&app, &grace, &token).await;
    page(&app, &grace, &again)
        .await
        .assert_inertia()
        .equals("state", "invalid")
        .missing("organization");
    accept(&app, &grace, &again).await.assert_redirect_to("/invitation");
    let memberships = Membership::query()
        .filter(Membership::user_id.eq(grace.id))
        .count()
        .await
        .expect("a count");
    assert_eq!(memberships, 1);
}

#[laravel::test(app = hosted)]
async fn a_changed_token_finds_nothing(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let grace = account(INVITED).await;
    invite(&app, &team, &team.owner, INVITED, Role::Member).await;
    let token = mailed_token(&mail, INVITED);
    let last = token.chars().last().expect("a character");
    let changed = format!("{}{}", &token[..42], if last == 'a' { 'b' } else { 'a' });

    for tampered in [changed.as_str(), &token[..42], &format!("{token}a"), "short"] {
        let opened = open_link(&app, &grace, tampered).await;
        page(&app, &grace, &opened)
            .await
            .assert_inertia()
            .equals("state", "invalid")
            .missing("organization");
        accept(&app, &grace, &opened).await.assert_redirect_to("/invitation");
    }
    assert_eq!(role_of(&team.organization, &grace).await, None);
}

#[laravel::test(app = hosted)]
async fn an_invitation_works_for_seven_days(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let grace = account(INVITED).await;
    invite(&app, &team, &team.owner, INVITED, Role::Member).await;
    let token = mailed_token(&mail, INVITED);

    app.travel(6.days().hours(23).minutes(59));
    let opened = open_link(&app, &grace, &token).await;
    page(&app, &grace, &opened)
        .await
        .assert_inertia()
        .equals("state", "ready");

    app.travel(2.minutes());
    page(&app, &grace, &opened)
        .await
        .assert_inertia()
        .equals("state", "invalid");
    accept(&app, &grace, &opened).await.assert_redirect_to("/invitation");
    assert_eq!(role_of(&team.organization, &grace).await, None);
}

#[laravel::test(app = hosted)]
async fn a_revoked_invitation_is_refused_even_after_its_link_was_opened(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let grace = account(INVITED).await;
    invite(&app, &team, &team.owner, INVITED, Role::Member).await;
    let token = mailed_token(&mail, INVITED);
    let opened = open_link(&app, &grace, &token).await;
    let invitation = Invitation::first_where(Invitation::email.eq(INVITED))
        .await
        .expect("a query")
        .expect("the invitation");

    app.delete(team.path(&format!("/invitations/{}", invitation.id)))
        .acting_as(&team.admin)
        .await
        .assert_redirect_to(team.path("/invitations"));

    page(&app, &grace, &opened)
        .await
        .assert_inertia()
        .equals("state", "invalid");
    accept(&app, &grace, &opened).await.assert_redirect_to("/invitation");
    assert_eq!(role_of(&team.organization, &grace).await, None);
    app.delete(team.path(&format!("/invitations/{}", invitation.id)))
        .acting_as(&team.admin)
        .await
        .assert_status(404);
}

#[laravel::test(app = hosted)]
async fn an_invitation_is_for_its_email_and_says_nothing_else_to_another_account(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let other = account("someone-else@example.test").await;
    invite(&app, &team, &team.owner, INVITED, Role::Admin).await;
    let token = mailed_token(&mail, INVITED);

    let opened = open_link(&app, &other, &token).await;
    page(&app, &other, &opened)
        .await
        .assert_dont_see("Example Works")
        .assert_dont_see(&team.organization.public_id)
        .assert_inertia()
        .equals("state", "wrong_account")
        .equals("email", INVITED)
        .missing("organization")
        .missing("role");
    accept(&app, &other, &opened).await.assert_redirect_to("/invitation");
    assert_eq!(role_of(&team.organization, &other).await, None);
}

#[laravel::test(app = hosted)]
async fn an_unverified_account_with_the_email_cannot_accept(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let grace = unverified_account(INVITED).await;
    invite(&app, &team, &team.owner, INVITED, Role::Member).await;
    let token = mailed_token(&mail, INVITED);

    let opened = open_link(&app, &grace, &token).await;
    page(&app, &grace, &opened)
        .await
        .assert_dont_see("Example Works")
        .assert_inertia()
        .equals("state", "unverified")
        .equals("email", INVITED)
        .missing("organization");
    accept(&app, &grace, &opened).await.assert_redirect_to("/invitation");
    assert_eq!(role_of(&team.organization, &grace).await, None);
}

#[laravel::test(app = hosted)]
async fn a_guest_logs_in_first_and_comes_back_to_the_invitation(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    account(INVITED).await;
    invite(&app, &team, &team.owner, INVITED, Role::Member).await;
    let token = mailed_token(&mail, INVITED);

    let opened = app.get(format!("/invitations/{token}")).await;
    opened.assert_redirect_to("/invitation");
    let asked = app.get("/invitation").with_cookies_from(&opened).await;
    asked.assert_redirect_to("/log-in");
    let logged_in = app
        .post("/log-in")
        .with_cookies_from(&asked)
        .form([("email", INVITED), ("password", PASSWORD)])
        .await;
    logged_in.assert_redirect_to("/invitation");
    app.get("/invitation")
        .with_cookies_from(&logged_in)
        .await
        .assert_inertia()
        .equals("state", "ready");
}

#[laravel::test(app = hosted)]
async fn a_member_or_a_waiting_invitation_is_not_invited_again(app: Application) {
    let _mail = mail::fake();
    let team = Team::new().await;

    invite(&app, &team, &team.owner, "member@example.test", Role::Admin)
        .await
        .assert_invalid(&["email"]);
    invite(&app, &team, &team.owner, INVITED, Role::Member)
        .await
        .assert_redirect_to(team.path("/invitations"));
    invite(&app, &team, &team.owner, INVITED, Role::Admin)
        .await
        .assert_invalid(&["email"]);
    app.assert_database_count("invitations", 1).await;
}

#[laravel::test(app = hosted)]
async fn an_accepted_invitation_never_changes_a_members_role(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let grace = account(INVITED).await;
    invite(&app, &team, &team.owner, INVITED, Role::Owner).await;
    let token = mailed_token(&mail, INVITED);
    join(&team.organization, &grace, Role::Member).await;

    let opened = open_link(&app, &grace, &token).await;
    page(&app, &grace, &opened)
        .await
        .assert_inertia()
        .equals("state", "already_member");
    accept(&app, &grace, &opened).await.assert_redirect_to("/invitation");
    assert_eq!(role_of(&team.organization, &grace).await, Some(Role::Member));
}

#[laravel::test(app = hosted)]
async fn fifty_invitations_wait_at_most(app: Application) {
    let _mail = mail::fake();
    let team = Team::new().await;
    for n in 0..PENDING_INVITATIONS_MAX {
        create!(Invitation {
            organization_id: team.organization.id,
            email: format!("waiting-{n}@example.test"),
            role: Role::Member,
            token_hash: Invitation::hash(&format!("token-{n}")),
            expires_at: Invitation::expiry_from_now(),
            sent_at: laravel::now(),
        })
        .await
        .expect("an invitation");
    }

    invite(&app, &team, &team.owner, INVITED, Role::Member)
        .await
        .assert_invalid(&["email"]);
    app.assert_database_count("invitations", 50).await;

    // An expired invitation no longer waits.
    let oldest = Invitation::first_where(Invitation::email.eq("waiting-0@example.test"))
        .await
        .expect("a query")
        .expect("the invitation");
    laravel::model::update!(Invitation::query().filter(Invitation::id.eq(oldest.id)) {
        expires_at: laravel::time::Timestamp::from(laravel::now() - 1.second()),
    })
    .await
    .expect("an update");
    invite(&app, &team, &team.owner, INVITED, Role::Member)
        .await
        .assert_redirect_to(team.path("/invitations"));
}

#[laravel::test(app = hosted)]
async fn one_account_sends_a_few_invitations_an_hour_from_any_address(app: Application) {
    let _mail = mail::fake();
    let team = Team::new().await;

    for n in 0..5 {
        invite(
            &app,
            &team,
            &team.owner,
            &format!("person-{n}@example.test"),
            Role::Member,
        )
        .await
        .assert_redirect_to(team.path("/invitations"));
    }
    app.post(team.path("/invitations"))
        .acting_as(&team.owner)
        .with_ip(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7)))
        .form([("email", "person-5@example.test"), ("role", "member")])
        .await
        .assert_status(429);
    let invitation = Invitation::first_where(Invitation::email.eq("person-0@example.test"))
        .await
        .expect("a query")
        .expect("the invitation");
    app.post(team.path(&format!("/invitations/{}/resend", invitation.id)))
        .acting_as(&team.owner)
        .await
        .assert_status(429);
    app.assert_database_count("invitations", 5).await;

    // Another account has its own count.
    invite(&app, &team, &team.admin, "person-5@example.test", Role::Member)
        .await
        .assert_redirect_to(team.path("/invitations"));
}

#[laravel::test(app = hosted)]
async fn a_resend_replaces_the_link(app: Application) {
    let mail = mail::fake();
    let team = Team::new().await;
    let grace = account(INVITED).await;
    invite(&app, &team, &team.owner, INVITED, Role::Member).await;
    let first = mailed_token(&mail, INVITED);
    let invitation = Invitation::first_where(Invitation::email.eq(INVITED))
        .await
        .expect("a query")
        .expect("the invitation");

    app.travel(6.days());
    app.post(team.path(&format!("/invitations/{}/resend", invitation.id)))
        .acting_as(&team.admin)
        .await
        .assert_redirect_to(team.path("/invitations"));
    let second = mailed_token(&mail, INVITED);
    assert_ne!(first, second);

    let old = open_link(&app, &grace, &first).await;
    page(&app, &grace, &old)
        .await
        .assert_inertia()
        .equals("state", "invalid");
    app.travel(6.days());
    let new = open_link(&app, &grace, &second).await;
    accept(&app, &grace, &new)
        .await
        .assert_redirect_to(team.organization.path());
    assert_eq!(role_of(&team.organization, &grace).await, Some(Role::Member));
}

#[laravel::test(app = hosted)]
async fn an_admin_cannot_resend_or_revoke_an_owners_invitation(app: Application) {
    let _mail = mail::fake();
    let team = Team::new().await;
    invite(&app, &team, &team.owner, INVITED, Role::Owner).await;
    let invitation = Invitation::first_where(Invitation::email.eq(INVITED))
        .await
        .expect("a query")
        .expect("the invitation");

    app.post(team.path(&format!("/invitations/{}/resend", invitation.id)))
        .acting_as(&team.admin)
        .await
        .assert_forbidden();
    app.delete(team.path(&format!("/invitations/{}", invitation.id)))
        .acting_as(&team.admin)
        .await
        .assert_forbidden();
    app.get(team.path("/invitations"))
        .acting_as(&team.admin)
        .await
        .assert_inertia()
        .equals("invitations.0.manageable", false)
        .equals("roles", json!(["admin", "billing", "member"]));
    let unchanged = Invitation::find_or_fail(invitation.id).await.expect("the invitation");
    assert_eq!(unchanged.revoked_at, None);
}

#[laravel::test(app = hosted)]
async fn an_invitation_of_another_organization_is_404(app: Application) {
    let _mail = mail::fake();
    let team = Team::new().await;
    let other = Team::numbered(1).await;
    invite(&app, &other, &other.owner, INVITED, Role::Member).await;
    let invitation = Invitation::first_where(Invitation::email.eq(INVITED))
        .await
        .expect("a query")
        .expect("the invitation");

    app.delete(team.path(&format!("/invitations/{}", invitation.id)))
        .acting_as(&team.owner)
        .await
        .assert_status(404);
    app.post(team.path(&format!("/invitations/{}/resend", invitation.id)))
        .acting_as(&team.owner)
        .await
        .assert_status(404);
}

#[laravel::test(app = hosted_with_few_attempts)]
async fn opening_and_accepting_links_is_limited_for_each_address(app: Application) {
    let grace = account(INVITED).await;
    let guessed = "a".repeat(43);

    for _ in 0..3 {
        app.get(format!("/invitations/{guessed}"))
            .acting_as(&grace)
            .await
            .assert_redirect_to("/invitation");
    }
    app.get(format!("/invitations/{guessed}"))
        .acting_as(&grace)
        .await
        .assert_status(429);
    app.post("/invitation").acting_as(&grace).await.assert_status(429);
    app.get(format!("/invitations/{guessed}"))
        .acting_as(&grace)
        .with_ip(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)))
        .await
        .assert_redirect_to("/invitation");
}
