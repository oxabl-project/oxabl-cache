//! The invitation's mail: short and plain, with the link that carries the token.

use laravel::mail::{Mailable, Message};

use crate::models::{INVITATION_DAYS, Role};

pub struct InvitationMail {
    pub organization: String,
    pub inviter: String,
    pub role: Role,
    /// The link, with the token. The token is stored only as its hash.
    pub url: String,
}

impl InvitationMail {
    pub fn new(organization: &str, inviter: &str, role: Role, token: &str) -> Self {
        Self {
            organization: organization.to_owned(),
            inviter: inviter.to_owned(),
            role,
            url: laravel::url::to(&format!("/invitations/{token}")),
        }
    }
}

impl Mailable for InvitationMail {
    fn build(&self) -> laravel::Result<Message> {
        let app = &laravel::config().app.name;
        let body = format!(
            "{inviter} invites you to join {organization} on {app} as {role}.\n\n\
             Open this link to accept. It works once, for {INVITATION_DAYS} days, and only for an \
             account with this email address:\n\n{url}\n\n\
             If you did not expect this invitation, ignore this mail.\n",
            inviter = self.inviter,
            organization = self.organization,
            role = self.role.label(),
            url = self.url,
        );

        Ok(Message::new()
            .subject(format!("Join {} on {app}", self.organization))
            .text(body))
    }
}
