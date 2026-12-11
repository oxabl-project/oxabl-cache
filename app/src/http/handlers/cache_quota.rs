//! `PUT /caches/{cache}/quota` and `DELETE /caches/{cache}/quota`: a cache's own hard quota, for a
//! tenant admin. A cache without one follows the tenant's hard quota, so a plan change reaches it at
//! once; its own is at most the tenant's, which the cache server checks.

use laravel::inertia::{self, HttpResponse};
use laravel::prelude::*;
use laravel::routing::Params;

use crate::cache::{CacheClient, CacheId, Error};
use crate::http::handlers::owner::{CacheAddress, cache_of};
use crate::http::handlers::sign_in_settings::Notice;
use crate::http::member::{Member, Place};

const GIB: u64 = 1 << 30;
/// A pebibyte in GiB: no tenant quota is near it, and the bytes stay exact in a JavaScript number.
const MOST_GIB: u64 = 1 << 20;
const NOT_A_SIZE: &str =
    "Write the cache's own limit in GiB, greater than 0 and with at most three decimals, such as 50 or 0.5.";

#[laravel::input]
#[validate(anyone)]
pub struct OwnQuotaForm {
    /// The cache's own hard quota in GiB, such as `50` or `0.5`.
    #[validate(max_length(32))]
    pub gib: Option<String>,
}

/// The bytes of a size in GiB with at most three decimals, or `None` for a text that is no size in
/// range.
fn bytes_of(gib: &str) -> Option<u64> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let (whole, fraction) = match gib.trim().split_once('.') {
        Some((whole, fraction)) if digits(fraction) && fraction.len() <= 3 => (whole, fraction),
        Some(_) => return None,
        None => (gib.trim(), ""),
    };
    if !digits(whole) {
        return None;
    }
    let whole: u64 = whole.parse().ok()?;
    let thousandths: u64 = format!("{fraction:0<3}").parse().ok()?;
    if whole > MOST_GIB || (whole == MOST_GIB && thousandths > 0) {
        return None;
    }
    let bytes = whole * GIB + thousandths * GIB / 1000;

    (bytes > 0).then_some(bytes)
}

/// Gives the cache its own hard quota.
pub async fn update(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    Valid(form): Valid<OwnQuotaForm>,
) -> laravel::Result<HttpResponse> {
    let cache = cache_of(&address)?;
    let Some(bytes) = form.gib.as_deref().and_then(bytes_of) else {
        return back_to_cache(&member.place, &cache, Notice::error(NOT_A_SIZE));
    };

    let notice = match client.set_cache_quota(&member.token, &cache, Some(bytes)).await {
        Ok(_) => Notice::ok("The cache has its own hard quota now. A change of the tenant's quota does not raise it."),
        Err(error) => refused(error)?,
    };

    back_to_cache(&member.place, &cache, notice)
}

/// Clears the cache's own hard quota: it follows the tenant's again.
pub async fn destroy(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
) -> laravel::Result<HttpResponse> {
    let cache = cache_of(&address)?;

    let notice = match client.set_cache_quota(&member.token, &cache, None).await {
        Ok(_) => Notice::ok("The cache follows the tenant's hard quota again."),
        Err(error) => refused(error)?,
    };

    back_to_cache(&member.place, &cache, notice)
}

fn refused(error: Error) -> laravel::Result<Notice> {
    match error {
        Error::Refused(refusal) if refusal.status == 404 => Err(laravel::abort(404)),
        error => Notice::refused(error),
    }
}

/// The cache page with the notice, after a full page load as every visit of the page is.
fn back_to_cache(place: &Place, cache: &CacheId, notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(place.path(&format!("/caches/{cache}")))
}
