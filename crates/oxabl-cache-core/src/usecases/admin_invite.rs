//! Administrator invitations: a tenant administrator invites a person who may never have
//! signed in, and that person redeems the invitation with a fresh ID token of the
//! tenant's sign-in.

use crate::domain::admin_invite::{
    AdminBound, AdminInvite, AdminVia, DEFAULT_INVITE_HOURS, MAX_INVITE_HOURS, MAX_PENDING_INVITES,
};
use crate::domain::principal::Caller;
use crate::domain::scope::{Grant, Scope, ScopeSet};
use crate::domain::tenant::TenantStatus;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::{InviteId, PrincipalId, TenantId};
use crate::ports::metadata::{MetaTx, User};
use crate::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::credential_text::{generate_invite, hash_secret, parse_invite};
use crate::usecases::events::raise_admin_bound;
use subtle::ConstantTimeEq;

const HOUR_SECS: i64 = 60 * 60;
const INVALID: &str = "the invitation is not valid";

/// A new invitation and its text, which is shown once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInvite {
    /// The stored invitation.
    pub invite: AdminInvite,
    /// What the invitee redeems: `oxi_` plus the id and the secret.
    pub text: String,
}

/// A redeemed invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redeemed {
    /// The new administrator.
    pub bound: AdminBound,
    /// Whether the redemption registered the person as a user.
    pub new_user: bool,
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Creates an invitation valid for `hours` (default [`DEFAULT_INVITE_HOURS`], at most
    /// [`MAX_INVITE_HOURS`]). A tenant has at most [`MAX_PENDING_INVITES`] pending. Needs
    /// `tenant:admin`.
    pub async fn create_admin_invite(
        &self,
        caller: &Caller,
        hours: Option<u32>,
    ) -> Result<NewInvite> {
        caller.require_tenant_admin()?;
        let hours = hours.unwrap_or(DEFAULT_INVITE_HOURS);
        if hours == 0 || hours > MAX_INVITE_HOURS {
            return Err(Error::bad_request("an invitation lasts 1 to 168 hours"));
        }
        let (id, secret, text) = generate_invite();
        let now = self.now();
        let invite = AdminInvite {
            id,
            tenant: caller.tenant,
            secret_hash: hash_secret(&secret),
            created_by: caller.principal,
            created_at: now,
            expires_at: now + i64::from(hours) * HOUR_SECS,
        };
        let stored = invite.clone();
        self.meta
            .transact_in(TxScope::Tenant(invite.tenant), move |tx| {
                tx.purge_admin_invites(&stored.tenant, now)?;
                if tx.pending_admin_invites(&stored.tenant, now)?.len() >= MAX_PENDING_INVITES {
                    return Err(Error::bad_request(
                        "a tenant has at most 16 pending invitations",
                    ));
                }
                if tx.insert_admin_invite(&stored)? {
                    Ok(())
                } else {
                    Err(Error::internal("a new invitation id collided"))
                }
            })
            .await?;
        Ok(NewInvite { invite, text })
    }

    /// The tenant's pending invitations, oldest first. Needs `tenant:admin`.
    pub async fn list_admin_invites(&self, caller: &Caller) -> Result<Vec<AdminInvite>> {
        caller.require_tenant_admin()?;
        let (tenant, now) = (caller.tenant, self.now());
        self.meta
            .read(move |tx| tx.pending_admin_invites(&tenant, now))
            .await
    }

    /// Revokes an invitation, which deletes it. Needs `tenant:admin`.
    pub async fn revoke_admin_invite(&self, caller: &Caller, id: InviteId) -> Result<()> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                if tx.delete_admin_invite(&tenant, &id)? {
                    Ok(())
                } else {
                    Err(Error::NotFound)
                }
            })
            .await
    }

    /// Redeems an invitation of an active tenant with `id_token`, which must prove the
    /// tenant's current sign-in pair as a sign-in change does: carry the issuer's required
    /// claim, be at most 10 minutes old and never used before. One transaction deletes the
    /// invitation, records the token as used, registers the person (or finds them; a
    /// disabled user is refused) and grants `tenant:admin`. Any refusal is `Forbidden` and
    /// leaves the invitation as it was.
    pub async fn redeem_admin_invite<V: IdentityVerifier>(
        &self,
        verifier: &V,
        tenant: TenantId,
        text: &str,
        id_token: &str,
    ) -> Result<Redeemed> {
        let (id, secret) = parse_invite(text).ok_or(Error::Forbidden(INVALID))?;
        let secret_hash = hash_secret(&secret);
        let now = self.now();
        let (sign_in, issuer) = self
            .meta
            .read(move |tx| {
                valid_invite(tx, &tenant, &id, &secret_hash, now)?;
                let sign_in = tx.sign_in(&tenant)?.ok_or(Error::Forbidden(INVALID))?;
                let issuer = tx
                    .issuer(&tenant, &sign_in.issuer)?
                    .ok_or(Error::Forbidden(INVALID))?;
                Ok((sign_in, issuer))
            })
            .await?;
        let proof = self
            .prove_pair(verifier, &issuer, &sign_in.client_id, id_token)
            .await?;
        let events = self.config.events;
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                let invite = valid_invite(tx, &tenant, &id, &secret_hash, now)?;
                if tx.sign_in(&tenant)?.as_ref() != Some(&sign_in) {
                    return Err(Error::Forbidden("the tenant's sign-in changed"));
                }
                if !tx.delete_admin_invite(&tenant, &id)? {
                    return Err(Error::Forbidden(INVALID));
                }
                proof.consume(tx, &tenant, now)?;
                let (principal, new_user) =
                    match tx.user_by_subject(&tenant, &sign_in.issuer, &proof.subject)? {
                        Some(user) if user.disabled_at.is_some() => {
                            return Err(Error::Forbidden("the person is disabled in this tenant"));
                        }
                        Some(user) => (user.id, false),
                        None => {
                            let user = User {
                                id: PrincipalId::random(),
                                tenant,
                                issuer: sign_in.issuer.clone(),
                                subject: proof.subject.clone(),
                                label: proof.label.clone(),
                                created_at: now,
                                disabled_at: None,
                            };
                            if !tx.insert_user(&user)? {
                                return Err(Error::internal("a new user id collided"));
                            }
                            (user.id, true)
                        }
                    };
                tx.set_grant(
                    &tenant,
                    &principal,
                    &Grant {
                        cache: None,
                        scopes: ScopeSet::EMPTY.with(Scope::TenantAdmin),
                    },
                )?;
                let bound = AdminBound {
                    tenant,
                    principal,
                    via: AdminVia::Invite {
                        invite: id,
                        created_by: invite.created_by,
                    },
                };
                raise_admin_bound(tx, events, &bound, now)?;
                Ok(Redeemed { bound, new_user })
            })
            .await
    }
}

/// The tenant's invitation when the tenant is active and the invitation is unexpired and
/// its secret matches, compared in constant time; `Forbidden` otherwise, alike.
fn valid_invite(
    tx: &dyn MetaTx,
    tenant: &TenantId,
    id: &InviteId,
    secret_hash: &[u8; 32],
    now: i64,
) -> Result<AdminInvite> {
    let active = tx
        .tenant(tenant)?
        .is_some_and(|found| found.status == TenantStatus::Active);
    let invite = tx.admin_invite(tenant, id)?;
    match invite {
        Some(invite)
            if active
                && bool::from(invite.secret_hash.ct_eq(secret_hash))
                && invite.expires_at > now =>
        {
            Ok(invite)
        }
        _ => Err(Error::Forbidden(INVALID)),
    }
}
