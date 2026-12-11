use serde_json::json;
use url::Url;

use super::tenant::open;
use crate::cli::CacheTomlArgs;
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

/// Clients before 0.4.0 refuse a file with `[login]` and turn the remote cache off.
const LOGIN_NOTE: &str = "the [login] table needs oxabl-cache-client 0.4.0 or later; an older client, \
including an oxabl release that embeds one, refuses the file and turns the remote cache off. \
While one still reads the file, commit it without the table.";

/// Prints the `.oxabl/cache.toml` of a cache as the server describes it now.
pub async fn run(context: &Context, args: CacheTomlArgs) -> Result<(), Failure> {
    let (admin, site) = open(context, &args.target).await?;
    let cache = args
        .cache
        .or(site.cache)
        .ok_or_else(|| Failure::usage("no cache: pass --cache or run in the repository"))?;
    if !admin.has_cache(&cache) {
        return Err(Failure::refused(format!("the tenant has no cache {cache}")));
    }
    let public = match &args.public_url {
        Some(text) => Url::parse(text).map_err(|_| Failure::usage("--public-url is not a URL"))?,
        None => site.target.server().clone(),
    };
    let text = admin.cache_toml(&cache, &public).await?;
    if text.lines().any(|line| line == "[login]") {
        eprintln!("note: {LOGIN_NOTE}");
    }
    if context.json {
        print_json(&json!({"cache": cache, "cache_toml": text}));
    } else {
        print!("{text}");
    }
    Ok(())
}
