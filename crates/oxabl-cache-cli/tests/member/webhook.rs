//! `webhook list|add|enable|remove`: a cache administrator manages the cache's customer
//! webhooks. The secret goes to a file and the listing never shows it or the full URL.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use oxabl_cache_e2e::netns;
use serde_json::Value;

use crate::approve::{ADDRESS, Joining};
use crate::support::cli::Output;
use crate::support::person::Person;

const URL: &str = "https://hooks.example.com/in/abcdefghijklmnopqrstuvwx?key=0123456789abcdefghij";
const PATH_PART: &str = "abcdefghijklmnopqrstuvwx";
const QUERY_PART: &str = "0123456789abcdefghij";

/// Everything the run printed, to check that `part` is not in it. A part shorter than 20
/// characters could match by chance.
fn assert_absent(output: &Output, part: &str, what: &str) {
    assert!(part.len() >= 20, "{what} is too short to check: {part}");
    assert!(
        !output.stdout.contains(part) && !output.stderr.contains(part),
        "{what} was printed:\n{output}"
    );
}

fn secret_of(person: &Person, name: &str) -> String {
    let text = fs::read_to_string(person.file(name)).expect("secret file");
    let secret = text.trim().to_owned();
    assert_eq!(secret.len(), 64, "the secret is 64 hex characters");
    assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()), "{secret}");
    secret
}

fn listed(person: &Person) -> Vec<Value> {
    person.cli(&["webhook", "list"]).ok().json()["webhooks"]
        .as_array()
        .expect("webhooks")
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_without_cache_admin_is_refused_and_changes_nothing() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let added = env
        .owner
        .cli(&[
            "webhook",
            "add",
            URL,
            "--secret-out",
            &env.owner.file("first").display().to_string(),
        ])
        .ok()
        .json();
    let id = added["id"].as_str().expect("id").to_owned();

    // The reader holds `read`; the tenant administrator holds no cache scope.
    for (who, person) in [
        ("a reader", env.reader().await),
        ("the tenant administrator", env.admin()),
    ] {
        let out = person.file("must-not-exist");
        let out_text = out.display().to_string();
        for args in [
            vec!["webhook", "list"],
            vec!["webhook", "add", URL, "--secret-out", &out_text],
            vec!["webhook", "enable", &id],
            vec!["webhook", "remove", &id],
        ] {
            let refused = person.cli(&args).exits(1);
            assert!(
                refused.stderr.contains("cache:admin"),
                "{who}, {args:?}: the refusal names the scope: {}",
                refused.stderr
            );
            assert!(
                refused.stdout.is_empty(),
                "{who}, {args:?}: nothing on stdout: {}",
                refused.stdout
            );
        }
        assert!(!out.exists(), "{who}: no secret file was made");
    }
    assert_eq!(
        listed(&env.owner).len(),
        1,
        "the refused calls changed nothing"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn add_writes_the_secret_to_a_private_file_and_never_prints_it() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let owner = &env.owner;
    let out = owner.file("hooks/secret");
    let out_text = out.display().to_string();

    let text = owner
        .text(&["webhook", "add", URL, "--secret-out", &out_text])
        .ok();
    let secret = secret_of(owner, "hooks/secret");
    assert_absent(&text, &secret, "the secret");
    assert_eq!(
        fs::metadata(&out).expect("file").permissions().mode() & 0o777,
        0o600,
        "the secret file is private"
    );
    assert!(
        text.stdout.contains(URL),
        "the full URL is shown once, by add: {}",
        text.stdout
    );
    assert!(text.stdout.contains("w_"), "{}", text.stdout);

    let before = fs::read_to_string(&out).expect("file");
    let again = owner
        .cli(&["webhook", "add", URL, "--secret-out", &out_text])
        .exits(1);
    assert!(again.stderr.contains("exists"), "{}", again.stderr);
    assert_absent(&again, &secret, "the secret");
    assert_eq!(
        fs::read_to_string(&out).expect("file"),
        before,
        "never overwritten"
    );
    assert_eq!(listed(owner).len(), 1, "a refused file adds no webhook");

    let second = owner.file("second");
    let json = owner
        .cli(&[
            "webhook",
            "add",
            "https://other.example.com/x",
            "--events",
            "join_request.created,quota.full",
            "--secret-out",
            &second.display().to_string(),
        ])
        .ok();
    let second_secret = secret_of(owner, "second");
    assert_ne!(second_secret, secret, "each webhook has its own secret");
    assert_absent(&json, &second_secret, "the second secret");
    let json = json.json();
    assert_eq!(json["url"], "https://other.example.com/x", "{json}");
    assert_eq!(
        json["events"],
        serde_json::json!(["join_request.created", "quota.full"])
    );
    assert_eq!(json["secret_file"], second.display().to_string());
    assert!(json.get("secret").is_none(), "{json}");

    let blocked = owner.file("blocked");
    fs::create_dir(&blocked).expect("directory");
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o500)).expect("mode");
    let ghost = blocked.join("secret");
    let unwritable = owner
        .cli(&[
            "webhook",
            "add",
            "https://third.example.com/x",
            "--secret-out",
            &ghost.display().to_string(),
        ])
        .exits(1);
    assert!(
        unwritable.stderr.contains("deleted again"),
        "a webhook whose secret nobody holds is deleted: {}",
        unwritable.stderr
    );
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).expect("mode");
    assert_eq!(listed(owner).len(), 2, "the third webhook is gone again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_shows_state_and_status_but_never_the_secret_or_the_full_url() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let owner = &env.owner;
    let none = owner.text(&["webhook", "list"]).ok();
    assert!(none.stdout.is_empty(), "{}", none.stdout);

    let out = owner.file("secret");
    let added = owner
        .cli(&[
            "webhook",
            "add",
            URL,
            "--secret-out",
            &out.display().to_string(),
        ])
        .ok()
        .json();
    let secret = secret_of(owner, "secret");

    let text = owner.text(&["webhook", "list"]).ok();
    let json = owner.cli(&["webhook", "list"]).ok();
    for (output, how) in [(&text, "text"), (&json, "json")] {
        assert_absent(output, &secret, "the secret");
        assert_absent(output, PATH_PART, "the URL's path");
        assert_absent(output, QUERY_PART, "the URL's query");
        assert!(
            output.stdout.contains("hooks.example.com"),
            "{how}: {}",
            output.stdout
        );
        assert!(
            output.stdout.contains(added["id"].as_str().expect("id")),
            "{how}: {}",
            output.stdout
        );
    }
    assert!(text.stdout.contains("ok"), "state: {}", text.stdout);
    let hook = &json.json()["webhooks"][0];
    assert_eq!(hook["host"], "hooks.example.com", "{hook}");
    assert_eq!(hook["state"], "ok");
    assert_eq!(hook["failures"], 0);
    assert_eq!(hook["last_status"], Value::Null, "no attempt yet");
    assert_eq!(
        hook["events"],
        serde_json::json!(["join_request.created", "quota.warning", "quota.full"]),
        "every kind by default"
    );
    assert!(
        hook.get("url").is_none() && hook.get("secret").is_none(),
        "{hook}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remove_and_enable_act_on_the_named_webhook() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let owner = &env.owner;
    let mut ids = Vec::new();
    for name in ["a", "b"] {
        let out = owner.file(name);
        let added = owner
            .cli(&[
                "webhook",
                "add",
                &format!("https://{name}.example.com/x"),
                "--secret-out",
                &out.display().to_string(),
            ])
            .ok()
            .json();
        ids.push(added["id"].as_str().expect("id").to_owned());
    }

    let enabled = owner.cli(&["webhook", "enable", &ids[0]]).ok().json();
    assert_eq!(enabled["id"], ids[0], "{enabled}");
    assert_eq!(enabled["state"], "ok");
    let text = owner.text(&["webhook", "enable", &ids[0]]).ok();
    assert!(text.stdout.contains(&ids[0]), "{}", text.stdout);

    let removed = owner.cli(&["webhook", "remove", &ids[0]]).ok().json();
    assert_eq!(removed["removed"], ids[0], "{removed}");
    let left: Vec<_> = listed(owner)
        .iter()
        .map(|hook| hook["id"].clone())
        .collect();
    assert_eq!(
        left,
        [Value::from(ids[1].clone())],
        "only the named webhook went"
    );

    let gone = owner.cli(&["webhook", "remove", &ids[0]]).exits(1);
    assert!(gone.stderr.contains("404"), "{}", gone.stderr);
    let gone = owner.cli(&["webhook", "enable", &ids[0]]).exits(1);
    assert!(gone.stderr.contains("404"), "{}", gone.stderr);
    let malformed = owner.cli(&["webhook", "remove", "../tokens"]).exits(2);
    assert!(
        malformed.stderr.contains("webhook id"),
        "{}",
        malformed.stderr
    );
    assert_eq!(listed(owner).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_url_the_server_refuses_is_refused_with_its_message_and_leaves_no_file() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let owner = &env.owner;
    for (url, message) in [
        ("http://hooks.example.com/in", "only https is allowed"),
        ("https://10.0.0.5/in", "the address is not allowed"),
        (
            "https://hooks.example.com:8443/in",
            "only port 443 is allowed",
        ),
    ] {
        let out = owner.file("refused");
        let refused = owner
            .cli(&[
                "webhook",
                "add",
                url,
                "--secret-out",
                &out.display().to_string(),
            ])
            .exits(1);
        assert!(
            refused.stderr.contains("400") && refused.stderr.contains(message),
            "{url}: the server's message: {}",
            refused.stderr
        );
        assert!(!out.exists(), "{url}: no secret file");
    }
    let unknown = owner
        .cli(&[
            "webhook",
            "add",
            URL,
            "--events",
            "token.created",
            "--secret-out",
            &owner.file("e").display().to_string(),
        ])
        .exits(1);
    assert!(unknown.stderr.contains("400"), "{}", unknown.stderr);
    assert!(listed(owner).is_empty(), "nothing was added");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cache_comes_from_the_flag_or_the_repository_and_needs_no_repository_with_both() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let mut owner_no_repo = Person::new("remote");
    owner_no_repo.use_token(
        &env.world
            .token("remote", &["read", "cache:admin"], &env.cache)
            .await,
    );
    let server = env.world.url();
    let tenant = env.world.tenant.clone();

    let nothing = owner_no_repo.cli(&["webhook", "list"]).exits(2);
    assert!(
        nothing.stderr.contains(".oxabl/cache.toml"),
        "{}",
        nothing.stderr
    );
    let no_cache = owner_no_repo
        .cli(&["webhook", "list", "--server", &server, "--tenant", &tenant])
        .exits(2);
    assert!(no_cache.stderr.contains("--cache"), "{}", no_cache.stderr);

    let out = owner_no_repo.file("secret");
    owner_no_repo
        .cli(&[
            "webhook",
            "add",
            URL,
            "--secret-out",
            &out.display().to_string(),
            "--server",
            &server,
            "--tenant",
            &tenant,
            "--cache",
            &env.cache,
        ])
        .ok();
    let hooks = owner_no_repo
        .cli(&[
            "webhook", "list", "--server", &server, "--tenant", &tenant, "--cache", &env.cache,
        ])
        .ok()
        .json();
    assert_eq!(
        hooks["webhooks"].as_array().expect("webhooks").len(),
        1,
        "{hooks}"
    );
    assert_eq!(
        listed(&env.owner).len(),
        1,
        "the repository's cache is the same one"
    );

    let other = owner_no_repo
        .cli(&[
            "webhook",
            "list",
            "--server",
            &server,
            "--tenant",
            &tenant,
            "--cache",
            "c_00000000000000000000000000",
        ])
        .exits(1);
    assert!(
        other.stderr.contains("c_00000000000000000000000000") && other.stderr.contains("404"),
        "{}",
        other.stderr
    );
    let bad = owner_no_repo
        .cli(&[
            "webhook", "list", "--server", &server, "--tenant", &tenant, "--cache", "main",
        ])
        .exits(2);
    assert!(bad.stderr.contains("cache id"), "{}", bad.stderr);
}
