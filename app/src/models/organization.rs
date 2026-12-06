use laravel::auth::{Authorizable, policy};
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

const PUBLIC_ID_PREFIX: &str = "o_";
const PUBLIC_ID_BODY_CHARS: usize = 26;
const CROCKFORD: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
const NAME_MAX: usize = 64;

/// An organization of the hosted service. It will own one tenant of the cache server: `tenant_id`
/// stays `None` until the tenant is provisioned, and `public_id` becomes the tenant's name.
#[model]
pub struct Organization {
    pub id: i64,
    /// `o_` and 26 lowercase Crockford base32 characters, random. It is the organization's
    /// address in the app (`/orgs/{public_id}`) and the name of its tenant on the cache server.
    pub public_id: String,
    pub name: String,
    pub tenant_id: Option<String>,
    #[default]
    pub status: OrganizationStatus,
    /// While `deleting` with a tenant: when the teardown sweep may delete the tenant, the server's
    /// `suspended_at` plus 31 days.
    pub delete_after: Option<Timestamp>,
    /// The plan's name in the configuration; `None` is the default plan.
    pub plan: Option<String>,
    pub stripe_customer_id: Option<String>,
    pub stripe_subscription_id: Option<String>,
    /// The subscription's one item, which a plan change in the portal names.
    pub stripe_subscription_item_id: Option<String>,
    /// Stripe's status of the subscription, such as `active` or `canceled`.
    pub subscription_status: Option<String>,
    /// The `created` time of the Stripe event whose subscription state is kept: an older event
    /// for the same subscription changes nothing.
    pub subscription_changed_at: Option<Timestamp>,
    /// The end of the period paid for.
    pub paid_until: Option<Timestamp>,
    /// The newest `invoice.paid` and `invoice.payment_failed` the app applied.
    pub paid_at: Option<Timestamp>,
    pub payment_failed_at: Option<Timestamp>,
    /// While a payment is due: the end of the 7 days of grace.
    pub grace_ends_at: Option<Timestamp>,
    /// When the app suspended the tenant for billing (the server's `suspended_at`).
    pub billing_suspended_at: Option<Timestamp>,
    /// The limits the app last set on the tenant, as JSON; `None` when unknown.
    pub tenant_limits: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Whether an organization is in use, deleting or lapsed. Deleting: its owner asked to delete
/// it, its tenant is suspended, and its pages offer only the account pages until the teardown
/// sweep removes it. Lapsed: its subscription ended, its tenant is suspended, and the sweep
/// removes it at `delete_after` unless a new subscription starts first; all its pages stay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum OrganizationStatus {
    #[default]
    Active,
    Deleting,
    Lapsed,
}

impl OrganizationStatus {
    /// The statuses the teardown sweep deletes at `delete_after`.
    pub const DOOMED: [Self; 2] = [Self::Deleting, Self::Lapsed];
}

/// What is kept of a deleted organization, outside it: its audit rows go with it. No name and no
/// person, only the ids the cache server and the app's logs know.
#[model]
pub struct DeletedOrganization {
    pub id: i64,
    pub public_id: String,
    pub tenant_id: Option<String>,
    pub deleted_at: Timestamp,
}

impl Organization {
    /// The rule for the name of a new organization, as the form shows it.
    pub const NAME_RULE: &str = "Use 1 to 64 characters: ASCII letters, digits, spaces and . , - _ & '. Start with a \
letter or a digit. Do not end with a space or put two spaces in a row.";

    /// A new random public id. The server needs a tenant name that is not empty and is unique;
    /// 122 random bits make a clash unlikely, and the unique index refuses one.
    pub fn new_public_id() -> String {
        let bits = u128::from_be_bytes(*laravel::str::uuid().as_bytes());
        let mut id = String::with_capacity(PUBLIC_ID_PREFIX.len() + PUBLIC_ID_BODY_CHARS);
        id.push_str(PUBLIC_ID_PREFIX);
        for index in (0..PUBLIC_ID_BODY_CHARS).rev() {
            let digit = (bits >> (index * 5)) & 0x1f;
            id.push(char::from(CROCKFORD[usize::try_from(digit).expect("five bits")]));
        }

        debug_assert!(Self::is_public_id(&id));
        id
    }

    /// Whether `text` has the shape of a public id, so an address that cannot name one is a 404
    /// without a query.
    pub fn is_public_id(text: &str) -> bool {
        text.strip_prefix(PUBLIC_ID_PREFIX).is_some_and(|body| {
            body.len() == PUBLIC_ID_BODY_CHARS && body.bytes().all(|byte| CROCKFORD.contains(&byte))
        })
    }

    /// Checks the name of an organization that is about to be made. Existing organizations keep
    /// their names. The cache server's rule for a tenant name is the same, so the two copies must
    /// agree on one table of examples.
    pub fn check_name(name: &str) -> Result<(), &'static str> {
        let bytes = name.as_bytes();
        let allowed = |byte: &u8| byte.is_ascii_alphanumeric() || b" .,-_&'".contains(byte);
        let valid = !bytes.is_empty()
            && bytes.len() <= NAME_MAX
            && bytes.iter().all(allowed)
            && bytes[0].is_ascii_alphanumeric()
            && !name.ends_with(' ')
            && !name.contains("  ");
        if valid { Ok(()) } else { Err(Self::NAME_RULE) }
    }

    /// The organization's pages: `/orgs/{public_id}`.
    pub fn path(&self) -> String {
        format!("/orgs/{}", self.public_id)
    }

    pub fn is_deleting(&self) -> bool {
        self.status == OrganizationStatus::Deleting
    }

    pub fn is_lapsed(&self) -> bool {
        self.status == OrganizationStatus::Lapsed
    }
}

/// What a person may do in an organization. These roles are the app's only: they grant nothing on
/// the cache server, where a tenant admin is bound through the identity provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    Billing,
    Member,
}

impl Role {
    pub const ALL: [Self; 4] = [Self::Owner, Self::Admin, Self::Billing, Self::Member];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Billing => "billing",
            Self::Member => "member",
        }
    }
}

/// One person's place in one organization.
#[model]
pub struct Membership {
    pub id: i64,
    pub organization_id: i64,
    pub user_id: i64,
    pub role: Role,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Authorizable for Membership {}

/// What a member may do in their organization, decided from their membership. Someone who is
/// not a member never reaches these checks: every organization route answers them 404.
///
/// - An owner may do everything, roles and owners included.
/// - An admin manages members and invitations, except owners and the owner role.
/// - Only an owner sets up the identity provider, which creates the organization's tenant.
/// - Owners, admins and billing read the usage; owners and billing manage billing; a member
///   sees the organization.
/// - Only an owner deletes the organization.
///
/// The organization keeps at least one owner; the handlers hold that rule, since it counts rows.
pub struct OrganizationPolicy;

#[policy]
impl OrganizationPolicy {
    pub fn view(_actor: &Membership) -> bool {
        true
    }

    /// The members' and invitations' pages with their actions, and the audit log.
    pub fn manage_members(actor: &Membership) -> bool {
        Self::is_manager(actor)
    }

    pub fn invite(actor: &Membership, role: &Role) -> bool {
        Self::may_give(actor, *role)
    }

    /// Resending or revoking an invitation that is for `role`.
    pub fn manage_invitation(actor: &Membership, role: &Role) -> bool {
        Self::may_give(actor, *role)
    }

    pub fn change_role(actor: &Membership, target: &Membership, role: &Role) -> bool {
        match actor.role {
            Role::Owner => true,
            Role::Admin => target.role != Role::Owner && *role != Role::Owner,
            Role::Billing | Role::Member => false,
        }
    }

    /// Removing `target`, or leaving when `target` is the actor's own membership.
    pub fn remove(actor: &Membership, target: &Membership) -> bool {
        if actor.id == target.id {
            return true;
        }
        match actor.role {
            Role::Owner => true,
            Role::Admin => target.role != Role::Owner,
            Role::Billing | Role::Member => false,
        }
    }

    pub fn read_audit_log(actor: &Membership) -> bool {
        Self::is_manager(actor)
    }

    /// The identity provider wizard, which creates the organization's tenant: owners only.
    pub fn set_up_sign_in(actor: &Membership) -> bool {
        actor.role == Role::Owner
    }

    /// This month's usage of the organization's tenant.
    pub fn read_usage(actor: &Membership) -> bool {
        matches!(actor.role, Role::Owner | Role::Admin | Role::Billing)
    }

    /// Deleting the organization, with its tenant: owners only.
    pub fn delete(actor: &Membership) -> bool {
        actor.role == Role::Owner
    }

    /// The billing page: its plan, its subscription and Stripe's portal.
    pub fn manage_billing(actor: &Membership) -> bool {
        matches!(actor.role, Role::Owner | Role::Billing)
    }
}

impl OrganizationPolicy {
    fn is_manager(actor: &Membership) -> bool {
        matches!(actor.role, Role::Owner | Role::Admin)
    }

    /// Whether the actor may make someone `role`: an owner any role, an admin any but owner.
    fn may_give(actor: &Membership, role: Role) -> bool {
        match actor.role {
            Role::Owner => true,
            Role::Admin => role != Role::Owner,
            Role::Billing | Role::Member => false,
        }
    }
}
