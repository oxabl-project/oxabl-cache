//! The audit log: one row for each organization action, with its actor, and no secret in it.

use app::hosted::organizations::invitation_mail::InvitationMail;
use app::models::{AuditEntry, Invitation, Organization, Role};
use laravel::mail;
use laravel::testing::prelude::*;

use crate::support::{Team, account, hosted, membership_in};

#[laravel::test(app = hosted)]
async fn each_action_writes_one_row_and_no_token(app: Application) {
    let mail = mail::fake();
    let ada = account("ada@example.test").await;
    let grace = account("grace@example.test").await;

    app.post("/orgs")
        .acting_as(&ada)
        .form([("name", "Example Works")])
        .await
        .assert_redirect();
    let organization = Organization::first_where(Organization::name.eq("Example Works"))
        .await
        .expect("a query")
        .expect("the organization");
    let path = organization.path();
    for (email, role) in [("grace@example.test", "admin"), ("alan@example.test", "member")] {
        app.post(format!("{path}/invitations"))
            .acting_as(&ada)
            .form([("email", email), ("role", role)])
            .await
            .assert_redirect();
    }
    let alans = Invitation::first_where(Invitation::email.eq("alan@example.test"))
        .await
        .expect("a query")
        .expect("the invitation");
    app.post(format!("{path}/invitations/{}/resend", alans.id))
        .acting_as(&ada)
        .await
        .assert_redirect();
    app.delete(format!("{path}/invitations/{}", alans.id))
        .acting_as(&ada)
        .await
        .assert_redirect();
    let tokens: Vec<String> = mail
        .queued::<InvitationMail>()
        .iter()
        .map(|queued| {
            let url = &queued.mailable().url;
            url[url.rfind('/').expect("a path") + 1..].to_owned()
        })
        .collect();
    assert_eq!(tokens.len(), 3);
    let graces = tokens[0].clone();
    let opened = app.get(format!("/invitations/{graces}")).acting_as(&grace).await;
    app.post("/invitation")
        .acting_as(&grace)
        .with_cookies_from(&opened)
        .await
        .assert_redirect_to(&path);
    let graces_membership = membership_in(&organization, &grace).await;
    app.put(format!("{path}/members/{}", graces_membership.id))
        .acting_as(&ada)
        .form([("role", "billing")])
        .await
        .assert_redirect();
    app.delete(format!("{path}/members/{}", graces_membership.id))
        .acting_as(&grace)
        .await
        .assert_redirect_to("/orgs");

    let entries = AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(organization.id))
        .order_by(AuditEntry::id.asc())
        .get()
        .await
        .expect("a query");
    let logged: Vec<(&str, Option<i64>, &str)> = entries
        .iter()
        .map(|entry| (entry.action.as_str(), entry.actor_id, entry.target.as_str()))
        .collect();
    assert_eq!(
        logged,
        [
            ("organization.created", Some(ada.id), "Example Works"),
            ("invitation.sent", Some(ada.id), "grace@example.test"),
            ("invitation.sent", Some(ada.id), "alan@example.test"),
            ("invitation.resent", Some(ada.id), "alan@example.test"),
            ("invitation.revoked", Some(ada.id), "alan@example.test"),
            ("invitation.accepted", Some(grace.id), "grace@example.test"),
            ("member.role_changed", Some(ada.id), "grace@example.test"),
            ("member.left", Some(grace.id), "grace@example.test"),
        ]
    );
    assert_eq!(entries[6].details["from"], "admin");
    assert_eq!(entries[6].details["to"], "billing");

    let hashes: Vec<String> = tokens.iter().map(|token| Invitation::hash(token)).collect();
    for entry in &entries {
        let written = format!("{} {} {}", entry.action, entry.target, entry.details);
        for secret in tokens.iter().chain(&hashes) {
            assert!(secret.len() >= 20, "a part long enough to mean a leak");
            assert!(
                !written.contains(secret.as_str()),
                "a token in the audit log: {written}"
            );
        }
    }

    let page = app.get(format!("{path}/audit-log")).acting_as(&ada).await;
    for secret in tokens.iter().chain(&hashes) {
        page.assert_dont_see(secret);
    }
    page.assert_inertia()
        .component("AuditLog")
        .has_count("entries", 8)
        .equals("entries.0.action", "member.left")
        .equals("entries.0.actor", format!("{} <grace@example.test>", grace.name));
}

#[laravel::test(app = hosted)]
async fn an_organizations_log_shows_only_its_own_rows(app: Application) {
    let _mail = mail::fake();
    let team = Team::new().await;
    let other = Team::numbered(1).await;
    app.post(other.path("/invitations"))
        .acting_as(&other.owner)
        .form([("email", "elsewhere@example.test"), ("role", Role::Member.label())])
        .await
        .assert_redirect();

    app.get(team.path("/audit-log"))
        .acting_as(&team.owner)
        .await
        .assert_dont_see("elsewhere@example.test")
        .assert_inertia()
        .has_count("entries", 0);
}
