//! The roles: who may invite, change and remove whom, and the owner the organization keeps.

use app::models::{AuditEntry, Invitation, Role};
use laravel::testing::prelude::*;

use crate::support::{Team, account, hosted, join, role_of};

const LAST_OWNER: &str = "An organization keeps at least one owner. Make someone else an owner first.";

const ROLES: [Role; 4] = [Role::Owner, Role::Admin, Role::Billing, Role::Member];

/// The rule as the product states it, written out: an owner invites with any role, an admin with
/// any but owner, billing and member with none.
const MAY_INVITE: [(Role, [bool; 4]); 4] = [
    (Role::Owner, [true, true, true, true]),
    (Role::Admin, [false, true, true, true]),
    (Role::Billing, [false, false, false, false]),
    (Role::Member, [false, false, false, false]),
];

#[laravel::test(app = hosted)]
async fn who_may_invite_with_which_role(app: Application) {
    let _mail = laravel::mail::fake();
    let team = Team::new().await;

    for (actor, allowed) in MAY_INVITE {
        for (role, allowed) in ROLES.into_iter().zip(allowed) {
            let email = format!("{}-invites-{}@example.test", actor.label(), role.label());
            let response = app
                .post(team.path("/invitations"))
                .acting_as(team.user(actor))
                .form([("email", email.as_str()), ("role", role.label())])
                .await;
            let made = Invitation::first_where(Invitation::email.eq(&email))
                .await
                .expect("a query");
            if allowed {
                response.assert_redirect_to(team.path("/invitations"));
                assert_eq!(
                    made.map(|invitation| invitation.role),
                    Some(role),
                    "{actor:?} invites {role:?}"
                );
            } else {
                response.assert_forbidden();
                assert!(made.is_none(), "{actor:?} invited {role:?}");
            }
        }
    }
}

/// Who may give which role to a member in each role: (actor, target, new role, allowed). The sole
/// owner's own demotion is the last-owner rule, tested apart.
const CHANGES: [(Role, Role, Role, bool); 14] = [
    (Role::Owner, Role::Member, Role::Owner, true),
    (Role::Owner, Role::Admin, Role::Billing, true),
    (Role::Owner, Role::Billing, Role::Admin, true),
    (Role::Admin, Role::Member, Role::Admin, true),
    (Role::Admin, Role::Billing, Role::Member, true),
    (Role::Admin, Role::Member, Role::Owner, false),
    (Role::Admin, Role::Owner, Role::Member, false),
    (Role::Admin, Role::Owner, Role::Admin, false),
    (Role::Billing, Role::Member, Role::Admin, false),
    (Role::Billing, Role::Billing, Role::Owner, false),
    (Role::Member, Role::Member, Role::Admin, false),
    (Role::Member, Role::Billing, Role::Member, false),
    (Role::Member, Role::Owner, Role::Member, false),
    (Role::Billing, Role::Owner, Role::Member, false),
];

#[laravel::test(app = hosted)]
async fn who_may_change_whose_role(app: Application) {
    for (n, (actor, target, role, allowed)) in CHANGES.into_iter().enumerate() {
        let team = Team::numbered(n + 1).await;
        let membership = team.membership(target).await;

        let response = app
            .put(team.path(&format!("/members/{}", membership.id)))
            .acting_as(team.user(actor))
            .form([("role", role.label())])
            .await;

        let now = role_of(&team.organization, team.user(target)).await;
        if allowed {
            response.assert_redirect_to(team.path("/members"));
            assert_eq!(now, Some(role), "{actor:?} makes {target:?} {role:?}");
        } else {
            response.assert_forbidden();
            assert_eq!(now, Some(target), "{actor:?} made {target:?} {role:?}");
        }
    }
}

/// Who may remove a member in each role: (actor, target, allowed). Each may remove itself, which
/// is leaving, except the sole owner.
const REMOVALS: [(Role, Role, bool); 10] = [
    (Role::Owner, Role::Admin, true),
    (Role::Owner, Role::Member, true),
    (Role::Admin, Role::Billing, true),
    (Role::Admin, Role::Member, true),
    (Role::Admin, Role::Owner, false),
    (Role::Billing, Role::Member, false),
    (Role::Member, Role::Billing, false),
    (Role::Member, Role::Admin, false),
    (Role::Member, Role::Member, true),
    (Role::Billing, Role::Billing, true),
];

#[laravel::test(app = hosted)]
async fn who_may_remove_whom(app: Application) {
    for (n, (actor, target, allowed)) in REMOVALS.into_iter().enumerate() {
        let team = Team::numbered(n + 1).await;
        let membership = team.membership(target).await;

        let response = app
            .delete(team.path(&format!("/members/{}", membership.id)))
            .acting_as(team.user(actor))
            .await;

        let now = role_of(&team.organization, team.user(target)).await;
        if allowed {
            response.assert_redirect();
            assert_eq!(now, None, "{actor:?} removes {target:?}");
        } else {
            response.assert_forbidden();
            assert_eq!(now, Some(target), "{actor:?} removed {target:?}");
        }
    }
}

#[laravel::test(app = hosted)]
async fn leaving_goes_back_to_the_list_and_ends_the_way_in(app: Application) {
    let team = Team::new().await;
    let membership = team.membership(Role::Member).await;

    app.delete(team.path(&format!("/members/{}", membership.id)))
        .acting_as(&team.member)
        .await
        .assert_redirect_to("/orgs");

    app.get(team.path("")).acting_as(&team.member).await.assert_status(404);
    let entry = AuditEntry::first_where(AuditEntry::action.eq("member.left"))
        .await
        .expect("a query")
        .expect("an audit entry");
    assert_eq!(
        (entry.actor_id, entry.target.as_str()),
        (Some(team.member.id), "member@example.test")
    );
}

#[laravel::test(app = hosted)]
async fn the_last_owner_cannot_leave_be_removed_or_be_demoted(app: Application) {
    let team = Team::new().await;
    let owner = team.membership(Role::Owner).await;

    for role in [Role::Admin, Role::Billing, Role::Member] {
        app.put(team.path(&format!("/members/{}", owner.id)))
            .acting_as(&team.owner)
            .form([("role", role.label())])
            .follow_redirects()
            .await
            .assert_inertia()
            .component("Members")
            .flash("notice.message", LAST_OWNER);
    }
    app.delete(team.path(&format!("/members/{}", owner.id)))
        .acting_as(&team.owner)
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("notice.message", LAST_OWNER);
    assert_eq!(role_of(&team.organization, &team.owner).await, Some(Role::Owner));

    // With a second owner, the first may step down, and then the second is the last.
    let second = account("second-owner@example.test").await;
    let second_membership = join(&team.organization, &second, Role::Owner).await;
    app.put(team.path(&format!("/members/{}", owner.id)))
        .acting_as(&second)
        .form([("role", "admin")])
        .await
        .assert_redirect_to(team.path("/members"));
    assert_eq!(role_of(&team.organization, &team.owner).await, Some(Role::Admin));

    app.delete(team.path(&format!("/members/{}", second_membership.id)))
        .acting_as(&second)
        .await
        .assert_redirect_to(team.path("/members"));
    app.delete(team.path(&format!("/members/{}", second_membership.id)))
        .acting_as(&team.owner)
        .await
        .assert_forbidden();
    assert_eq!(role_of(&team.organization, &second).await, Some(Role::Owner));
}

#[laravel::test(app = hosted)]
async fn the_pages_of_managers_are_for_owners_and_admins(app: Application) {
    let team = Team::new().await;

    for role in ROLES {
        let user = team.user(role);
        app.get(team.path("")).acting_as(user).await.assert_ok();
        app.get(team.path("/members")).acting_as(user).await.assert_ok();
        let manager = matches!(role, Role::Owner | Role::Admin);
        for path in ["/invitations", "/audit-log"] {
            let response = app.get(team.path(path)).acting_as(user).await;
            if manager {
                response.assert_ok();
            } else {
                response.assert_forbidden();
            }
        }
    }
}

#[laravel::test(app = hosted)]
async fn the_members_page_offers_each_viewer_only_what_it_may_do(app: Application) {
    let team = Team::new().await;

    let as_admin = app.get(team.path("/members")).acting_as(&team.admin).await;
    let page = as_admin.assert_inertia();
    page.component("Members")
        .equals("members.0.email", "owner@example.test")
        .equals("members.0.roles", json!([]))
        .equals("members.0.removable", false)
        .equals("members.3.email", "member@example.test")
        .equals("members.3.roles", json!(["admin", "billing", "member"]))
        .equals("members.3.removable", true);

    app.get(team.path("/members"))
        .acting_as(&team.member)
        .await
        .assert_inertia()
        .equals("members.0.roles", json!([]))
        .equals("members.3.you", true)
        .equals("members.3.roles", json!([]))
        .equals("members.3.removable", true)
        .equals("can_invite", false);
}
