//! The Laravel Cloud app build adds the WebAssembly standard library that Cloud's Rust
//! buildpack leaves out (`deploy/cloud/wasm-std.sh`). It installs only the pinned version,
//! checked against its pinned SHA-256, and leaves a toolchain that has the target alone.
//! These tests stub `rustc` and use no network; a Cloud build runs the download.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TARGET: &str = "wasm32-unknown-unknown";

fn repo_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn script() -> PathBuf {
    repo_dir().join("deploy/cloud/wasm-std.sh")
}

/// The value of `<key> = "<value>"` or `<key>=<value>` on its own line.
fn setting(text: &str, key: &str) -> String {
    text.lines()
        .find_map(|line| {
            let rest = line.strip_prefix(key)?.trim_start();
            let value = rest.strip_prefix('=')?.trim();
            Some(value.trim_matches('"').to_owned())
        })
        .unwrap_or_else(|| panic!("no {key} setting"))
}

/// A fresh directory with a stub `rustc` that reports `version` and a sysroot inside it.
fn fixture(name: &str, version: &str) -> (PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clear the fixture");
    }
    let bin = dir.join("bin");
    let sysroot = dir.join("sysroot");
    std::fs::create_dir_all(&bin).expect("create bin");
    std::fs::create_dir_all(sysroot.join("lib/rustlib/aarch64-unknown-linux-gnu/lib"))
        .expect("create the sysroot");
    let stub = bin.join("rustc");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\ncase \"$1\" in\n--print) echo '{}' ;;\n--version) echo 'rustc {version} (fake 2026-01-01)' ;;\n*) exit 9 ;;\nesac\n",
            sysroot.display()
        ),
    )
    .expect("write the stub");
    std::fs::set_permissions(&stub, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("make the stub executable");
    (dir, sysroot)
}

fn run(dir: &Path) -> Output {
    let mut paths = vec![dir.join("bin")];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").expect("PATH is set"),
    ));
    Command::new("sh")
        .arg(script())
        .arg(dir.join("cache"))
        .env_clear()
        .env("PATH", std::env::join_paths(paths).expect("join PATH"))
        .output()
        .expect("run wasm-std.sh")
}

fn text(output: &Output) -> String {
    format!(
        "exit {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn pinned_version() -> String {
    setting(
        &std::fs::read_to_string(script()).expect("read wasm-std.sh"),
        "version",
    )
}

#[test]
fn the_pinned_rust_std_is_the_channel_of_both_toolchain_files() {
    let pinned = pinned_version();
    for file in ["rust-toolchain.toml", "app/rust-toolchain.toml"] {
        let toml = std::fs::read_to_string(repo_dir().join(file)).expect("read the toolchain file");
        assert_eq!(
            setting(&toml, "channel"),
            pinned,
            "{file}'s channel is not the rust-std version deploy/cloud/wasm-std.sh pins; update its version and sha256"
        );
    }
}

#[test]
fn a_toolchain_that_has_the_target_is_left_alone() {
    let (dir, sysroot) = fixture("wasm-std-present", "0.0.0-not-pinned");
    std::fs::create_dir_all(sysroot.join("lib/rustlib").join(TARGET).join("lib"))
        .expect("create the target");
    let output = run(&dir);
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("is present"),
        "{}",
        text(&output)
    );
    assert!(
        !dir.join("cache").exists(),
        "it fetched something: {}",
        text(&output)
    );
}

#[test]
fn a_rustc_of_another_version_is_refused_before_any_download() {
    let (dir, sysroot) = fixture("wasm-std-other-version", "1.0.0");
    let output = run(&dir);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("rustc is 1.0.0"),
        "{}",
        text(&output)
    );
    assert!(
        !dir.join("cache").exists(),
        "it fetched something: {}",
        text(&output)
    );
    assert!(!sysroot.join("lib/rustlib").join(TARGET).exists());
}

#[test]
fn an_archive_that_does_not_match_the_pinned_hash_is_removed_and_nothing_is_installed() {
    let version = pinned_version();
    let (dir, sysroot) = fixture("wasm-std-bad-hash", &version);
    let cache = dir.join("cache");
    std::fs::create_dir_all(&cache).expect("create the cache");
    let archive = cache.join(format!("rust-std-{version}-{TARGET}.tar.xz"));
    std::fs::write(&archive, b"not the official archive").expect("write the fake archive");

    let output = run(&dir);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("does not match the pinned SHA-256"),
        "{}",
        text(&output)
    );
    assert!(!archive.exists(), "the bad archive was kept");
    assert!(!sysroot.join("lib/rustlib").join(TARGET).exists());
}
