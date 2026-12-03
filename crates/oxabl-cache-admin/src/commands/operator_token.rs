//! `operator-token ...`.

use crate::cli::OperatorTokenCommand;
use crate::client::Admin;
use crate::error::Failure;
use crate::ids::path_id;
use crate::output::{print_fields, print_json, print_table};
use crate::units::parse_days;
use reqwest::Method;
use serde_json::{Map, Value, json};

pub fn run(admin: &Admin, json: bool, command: OperatorTokenCommand) -> Result<(), Failure> {
    match command {
        OperatorTokenCommand::Create {
            expires,
            scopes,
            name,
        } => {
            let mut body = Map::new();
            body.insert("name".into(), name.into());
            if let Some(scopes) = scopes {
                body.insert("scopes".into(), parse_scopes(&scopes)?.into());
            }
            if let Some(expires) = expires {
                body.insert("expires_in_days".into(), parse_days(&expires)?.into());
            }
            let created = admin.json(
                Method::POST,
                "/admin/v1/operator-tokens",
                Some(&Value::Object(body)),
            )?;
            if json {
                print_json(&created);
            } else {
                print_fields(&created, &["id", "expires_at", "scopes", "token"]);
            }
        }
        OperatorTokenCommand::List => {
            let listed = admin.json(Method::GET, "/admin/v1/operator-tokens", None)?;
            let tokens = listed["operator_tokens"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if json {
                print_json(&json!({ "operator_tokens": tokens }));
            } else {
                print_table(
                    &tokens,
                    &[
                        "id",
                        "name",
                        "created_at",
                        "expires_at",
                        "revoked_at",
                        "scopes",
                    ],
                );
            }
        }
        OperatorTokenCommand::Revoke { id } => {
            let path = format!("/admin/v1/operator-tokens/{}", path_id(&id)?);
            admin.json(Method::DELETE, &path, None)?;
            if json {
                print_json(&json!({ "revoked": id }));
            } else {
                println!("revoked {id}");
            }
        }
    }
    Ok(())
}

/// Splits `tenants:read,usage` into names; the server checks each name.
fn parse_scopes(text: &str) -> Result<Vec<String>, Failure> {
    let names: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return Err(Failure::usage(
            "--scopes names at least one scope, such as tenants:read",
        ));
    }
    Ok(names)
}
