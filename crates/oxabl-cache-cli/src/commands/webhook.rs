use std::path::Path;

use oxabl_cache_client::{TenantError, WebhookAdmin, WebhookInfo};
use serde_json::{Value, json};

use super::tenant::site;
use crate::cli::{TargetArgs, WebhookArgs, WebhookCommand};
use crate::context::Context;
use crate::failure::Failure;
use crate::output::{print_fields, print_json};
use crate::secrets;

/// `disabled` after three days of failures, `failing` while attempts fail, else `ok`.
fn state(hook: &WebhookInfo) -> &'static str {
    if hook.disabled_at.is_some() {
        "disabled"
    } else if hook.failures > 0 {
        "failing"
    } else {
        "ok"
    }
}

fn hook_json(hook: &WebhookInfo) -> Value {
    json!({
        "id": hook.id,
        "host": hook.host,
        "events": hook.events,
        "state": state(hook),
        "created_by": hook.created_by,
        "created_at": hook.created_at,
        "last_attempt_at": hook.last_attempt_at,
        "last_status": hook.last_status,
        "failures": hook.failures,
        "disabled_at": hook.disabled_at,
    })
}

/// A member without `cache:admin` gets the server's 403; this says what the command needs.
/// `about_cache` is for calls on the cache itself, where a 404 means the cache is unknown to
/// the credential; on a webhook it means the webhook is.
fn refusal(error: TenantError, cache: &str, args: &TargetArgs, about_cache: bool) -> Failure {
    let credential = match &args.admin_token_file {
        Some(path) => format!("the token {}", path.display()),
        None => "the credential".to_owned(),
    };
    match error {
        TenantError::Authentication => Failure::refused(format!(
            "{error}: webhook commands need a credential with cache:admin on {cache}"
        )),
        TenantError::Refused {
            status: 403,
            code: Some(code),
            ..
        } if code == "forbidden" => Failure::refused(format!(
            "{credential} does not carry cache:admin on {cache}: webhook commands need it; sign in as an administrator of the cache (`oxabl-cache login`) or pass --admin-token-file"
        )),
        TenantError::Refused {
            status: 404,
            code: Some(code),
            ..
        } if code == "not_found" && about_cache => Failure::refused(format!(
            "the server has no cache {cache} that {credential} may use (404)"
        )),
        other => other.into(),
    }
}

async fn add(
    admin: &WebhookAdmin,
    refuse: &impl Fn(TenantError) -> Failure,
    json: bool,
    url: &str,
    events: Option<&[String]>,
    out: &Path,
) -> Result<(), Failure> {
    let created = admin.add_webhook(url, events).await.map_err(refuse)?;
    if let Err(failure) = secrets::write_new_secret_file(out, &created.secret) {
        return Err(match admin.remove_webhook(&created.info.id).await {
            Ok(()) => Failure::refused(format!(
                "{failure}; the webhook {} was deleted again",
                created.info.id
            )),
            Err(error) => Failure::refused(format!(
                "{failure}; the webhook {} still exists and nobody holds its secret ({error}): delete it with `oxabl-cache webhook remove {}`",
                created.info.id, created.info.id
            )),
        });
    }
    let hook = &created.info;
    if json {
        let mut value = hook_json(hook);
        value["url"] = json!(created.url);
        value["secret_file"] = json!(out);
        print_json(&value);
    } else {
        print_fields(&[
            ("id", hook.id.clone()),
            ("url", created.url),
            ("events", hook.events.join(", ")),
            ("secret file", out.display().to_string()),
        ]);
    }
    Ok(())
}

fn print_list(hooks: &[WebhookInfo]) {
    for hook in hooks {
        let status = hook.last_status.as_deref().unwrap_or("-");
        println!(
            "{:<30} {:<32} {:<9} {:<14} {:>3}  {}",
            hook.id,
            hook.host,
            state(hook),
            status,
            hook.failures,
            hook.events.join(",")
        );
    }
}

pub async fn run(context: &Context, args: WebhookArgs) -> Result<(), Failure> {
    let site = site(context, &args.target)?;
    let cache = args
        .cache
        .or(site.cache)
        .ok_or_else(|| Failure::usage("no cache: pass --cache or run in the repository"))?;
    let refuse = |error| refusal(error, &cache, &args.target, false);
    let refuse_cache = |error| refusal(error, &cache, &args.target, true);
    if let WebhookCommand::Add { secret_out, .. } = &args.command {
        secrets::ensure_absent(secret_out)?;
    }
    let admin = WebhookAdmin::open(&site.target, &cache)
        .await
        .map_err(refuse_cache)?;
    match args.command {
        WebhookCommand::List => {
            let hooks = admin.list_webhooks().await.map_err(refuse_cache)?;
            if context.json {
                print_json(&json!({"webhooks": hooks.iter().map(hook_json).collect::<Vec<_>>()}));
            } else {
                print_list(&hooks);
            }
        }
        WebhookCommand::Add {
            url,
            events,
            secret_out,
        } => {
            add(
                &admin,
                &refuse_cache,
                context.json,
                &url,
                events.as_deref(),
                &secret_out,
            )
            .await?;
        }
        WebhookCommand::Enable { id } => {
            let hook = admin.enable_webhook(&id).await.map_err(refuse)?;
            if context.json {
                print_json(&hook_json(&hook));
            } else {
                println!("enabled {}", hook.id);
            }
        }
        WebhookCommand::Remove { id } => {
            admin.remove_webhook(&id).await.map_err(refuse)?;
            if context.json {
                print_json(&json!({"removed": id}));
            } else {
                println!("removed {id}");
            }
        }
    }
    Ok(())
}
