//! Every `.oxabl/cache.toml` a writer produces is read by the oldest client the project
//! supports, so a change that raises the format fails here and shows its cost. `cache-toml`
//! and `init` are checked the same way in the command line's tests.

use std::fs;
use std::path::Path;

use oxabl_cache_client::{Config, Invite};
use oxabl_cache_e2e::released_readers::{BEFORE_LOGIN, OLDEST_SUPPORTED, ReleasedReader};
use oxabl_cache_e2e::workdir::TestDir;

/// The files the app's `.oxabl/cache.toml` panel writes; the app's tests check them byte for byte.
const APP_FILES: [&str; 3] = [
    "app-without-login.toml",
    "app-login.toml",
    "app-flow-clients.toml",
];

fn recorded(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/e2e/cache-toml")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn repo_with(text: &str) -> TestDir {
    let repo = TestDir::new("compat").expect("directory");
    fs::create_dir_all(repo.path().join(".oxabl")).expect("directory");
    fs::write(repo.path().join(".oxabl/cache.toml"), text).expect("file");
    repo
}

/// `text` is read by the oldest supported release, by today's client, and, without `[login]`, by
/// the releases before `[login]`.
fn read_by_every_supported_client(name: &str, text: &str) {
    let readers: &[ReleasedReader] = if text.contains("[login]") {
        &[OLDEST_SUPPORTED]
    } else {
        &[OLDEST_SUPPORTED, BEFORE_LOGIN]
    };
    for reader in readers {
        assert_eq!(
            reader.refusal(text),
            None,
            "{name}: oxabl-cache-client {} refuses the file:\n{text}",
            reader.releases
        );
    }
    if let Err(error) = Config::from_repo(repo_with(text).path()) {
        panic!("{name}: today's client refuses the file: {error}");
    }
}

#[test]
fn the_files_the_app_writes_are_read_by_the_oldest_supported_client() {
    for name in APP_FILES {
        read_by_every_supported_client(name, &recorded(name));
    }
}

#[test]
fn the_files_invites_write_are_read_by_the_oldest_supported_client() {
    let repo = repo_with(&recorded("app-without-login.toml"));
    let pinned = Config::from_repo(repo.path()).expect("the pins");
    let sign_in = Some(("https://idp.example.com/people", "spa-client"));
    let invites = [
        ("no sign-in", Invite::new(&pinned, "Codebase", None)),
        ("sign-in", Invite::new(&pinned, "Codebase", sign_in)),
        (
            "flow clients",
            Invite::new(&pinned, "Codebase", sign_in)
                .and_then(|invite| invite.with_flow_clients(Some("native"), Some("loopback"))),
        ),
    ];
    for (name, invite) in invites {
        let text = invite.expect("an invite").cache_toml();
        read_by_every_supported_client(name, &text);
    }
}

#[test]
fn the_released_readers_refuse_what_their_releases_refuse() {
    let plain = recorded("app-without-login.toml");
    let login = recorded("app-login.toml");
    assert_eq!(
        BEFORE_LOGIN.refusal(&login).as_deref(),
        Some("unknown key `login`")
    );
    for format in [1, 2] {
        assert_eq!(
            OLDEST_SUPPORTED
                .refusal(&format!("format = {format}\n{plain}"))
                .as_deref(),
            Some("unknown key `format`"),
            "a file that names its format, even format 1, needs a client newer than 0.5.0"
        );
    }
    assert_eq!(
        OLDEST_SUPPORTED
            .refusal(&format!("{login}client_secret = \"x\"\n"))
            .as_deref(),
        Some("unknown key `login.client_secret`")
    );
    assert_eq!(
        OLDEST_SUPPORTED
            .refusal(&plain.replace("min_roster_version = 12\n", ""))
            .as_deref(),
        Some("`min_roster_version` is not a version")
    );
}
