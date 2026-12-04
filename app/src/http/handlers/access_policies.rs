//! `POST /settings/sign-in/access-policies` and `DELETE /settings/sign-in/access-policies/{name}`:
//! who may sign in through which claim, and what they get.

use laravel::inertia::HttpResponse;
use laravel::prelude::*;

use crate::cache::{CacheClient, CacheId, GRANTS_MAX, NewAccessPolicy, PolicyGrant};
use crate::http::handlers::sign_in_settings::{Notice, back_to_settings};
use crate::http::member::Member;

/// The route's `{name}`, by name, since an organization's address has `{org}` before it.
#[derive(serde::Deserialize)]
pub struct PolicyAddress {
    name: String,
}

const NAME_BYTES_MAX: usize = 128;
const CLAIM_BYTES_MAX: usize = 128;
const VALUE_BYTES_MAX: usize = 512;

/// The policy form. Its fields are checked here, with the limits the server states, so the page
/// names every problem at once; the server stays the authority.
#[laravel::input]
#[validate(anyone)]
pub struct NewPolicy {
    #[validate(max_length(512))]
    pub name: Option<String>,
    #[validate(max_length(2048))]
    pub issuer: Option<String>,
    #[validate(max_length(512))]
    pub claim: Option<String>,
    #[validate(max_length(2048))]
    pub value: Option<String>,
    /// The caches the policy grants `read` on.
    pub read: Option<Vec<String>>,
    /// The caches it also grants `write:personal` on; each must be in `read`.
    pub write_personal: Option<Vec<String>>,
}

impl NewPolicy {
    fn checked(self) -> Result<NewAccessPolicy, Vec<&'static str>> {
        let mut problems = Vec::new();
        let name = self.name.unwrap_or_default();
        let issuer = self.issuer.unwrap_or_default();
        let claim = self.claim.unwrap_or_default();
        let value = self.value.unwrap_or_default();
        let read = self.read.unwrap_or_default();
        let write_personal = self.write_personal.unwrap_or_default();
        if name.is_empty() || name.len() > NAME_BYTES_MAX || name.chars().any(char::is_control) {
            problems.push("The name is 1 to 128 printable characters.");
        }
        if issuer.is_empty() {
            problems.push("Pick an issuer.");
        }
        if claim.is_empty() || claim.len() > CLAIM_BYTES_MAX || !claim.bytes().all(|byte| byte.is_ascii_graphic()) {
            problems.push("The claim is 1 to 128 printable ASCII characters.");
        }
        if value.is_empty() || value.len() > VALUE_BYTES_MAX {
            problems.push("The value is 1 to 512 bytes.");
        }
        if read.is_empty() {
            problems.push("Grant read on at least one cache.");
        }
        let caches: Option<Vec<CacheId>> = read.iter().map(|cache| cache.parse().ok()).collect();
        let writes_read = write_personal.iter().all(|cache| read.contains(cache));
        if read.len() > GRANTS_MAX || caches.is_none() || !writes_read {
            problems.push("A grant names a cache that is not one of the tenant's.");
        }
        if !problems.is_empty() {
            return Err(problems);
        }

        let grants = read
            .iter()
            .zip(caches.unwrap_or_default())
            .map(|(text, cache)| PolicyGrant {
                cache,
                scopes: if write_personal.contains(text) {
                    vec!["read".into(), "write:personal".into()]
                } else {
                    vec!["read".into()]
                },
            })
            .collect();

        Ok(NewAccessPolicy {
            name,
            issuer,
            claim,
            value,
            grants,
        })
    }
}

pub async fn store(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Valid(input): Valid<NewPolicy>,
) -> laravel::Result<HttpResponse> {
    let policy = match input.checked() {
        Ok(policy) => policy,
        Err(problems) => return back_to_settings(&member.place, Notice::error(problems.join(" "))),
    };

    let notice = match client.create_access_policy(&member.token, &policy).await {
        Ok(saved) if saved.created => Notice::ok(format!("The policy {} is saved.", saved.name)),
        Ok(saved) => Notice::ok(format!("The policy {} was already saved as it is.", saved.name)),
        Err(error) if error.is_conflict("exists") => Notice::error(format!(
            "Another policy is named {}. Pick another name, or delete that policy first.",
            policy.name
        )),
        Err(error) => Notice::refused(error)?,
    };

    back_to_settings(&member.place, notice)
}

pub async fn destroy(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(PolicyAddress { name }): Params<PolicyAddress>,
) -> laravel::Result<HttpResponse> {
    let notice = match client.delete_access_policy(&member.token, &name).await {
        Ok(()) => Notice::ok(format!("The policy {name} is deleted.")),
        Err(error) if error.is_not_found() => Notice::error(format!("No policy is named {name}.")),
        Err(error) => Notice::refused(error)?,
    };

    back_to_settings(&member.place, notice)
}
