//! The libfaketime preload library of the devshell, to run a server under a clock of the test's choosing.

use std::path::PathBuf;
use std::process::Command;

/// A specification that freezes the clock at the present instant, so that signatures checked by
/// another process (an S3 server) stay inside its clock-skew window.
pub fn frozen_now() -> String {
    let output = Command::new("date")
        .arg("+%Y-%m-%d %H:%M:%S")
        .output()
        .expect("run date");
    assert!(output.status.success(), "date failed");
    String::from_utf8(output.stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

/// Environment variables that run a program under `spec` (a libfaketime time specification:
/// a plain timestamp freezes the clock there, including the monotonic clock).
pub fn environment(spec: &str) -> Vec<(&'static str, String)> {
    let library = library().display().to_string();
    vec![
        ("LD_PRELOAD", library),
        ("FAKETIME", spec.to_owned()),
        ("FAKETIME_NO_CACHE", "1".to_owned()),
    ]
}

/// Environment variables that run a program under the offset written in `file` (such as
/// `+0` or `+15d`), read again at every clock call so a test can move the clock while the
/// program runs. Monotonic clocks stay real, so timers keep their pace.
pub fn adjustable(file: &std::path::Path) -> Vec<(String, String)> {
    vec![
        ("LD_PRELOAD".to_owned(), library().display().to_string()),
        (
            "FAKETIME_TIMESTAMP_FILE".to_owned(),
            file.display().to_string(),
        ),
        ("FAKETIME_NO_CACHE".to_owned(), "1".to_owned()),
        ("FAKETIME_DONT_FAKE_MONOTONIC".to_owned(), "1".to_owned()),
    ]
}

/// Writes `offset` (such as `+0` or `+15d`) to the file of [`adjustable`] in one step.
/// libfaketime reads the file at every clock call and ends the program when it reads a
/// partial time, so the text goes to a sibling file that is then renamed into place.
pub fn set_offset(file: &std::path::Path, offset: &str) {
    let staged = file.with_extension("next");
    std::fs::write(&staged, offset).expect("clock offset");
    std::fs::rename(&staged, file).expect("clock offset in place");
}

/// The multi-threaded libfaketime library next to the `faketime` binary on `PATH`.
pub fn library() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let binary = std::env::split_paths(&path)
        .map(|dir| dir.join("faketime"))
        .find(|candidate| candidate.is_file())
        .expect("libfaketime is on PATH in the devshell (nix develop)");
    let root = binary
        .canonicalize()
        .expect("resolve faketime")
        .parent()
        .and_then(|bin| bin.parent())
        .expect("faketime lives in a bin directory")
        .to_owned();
    let library = root.join("lib/libfaketimeMT.so.1");
    assert!(library.is_file(), "{} is missing", library.display());
    library
}
