//! An event sink for a server: a fake receiver on an address of the test's network namespace,
//! trusted through `[notify] extra_ca_file`, and the server options that point at it.

use super::server::Options;
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::receiver::Receiver;
use std::path::{Path, PathBuf};

/// The receiver's address; `[notify] allowed_private_ranges` lets the server reach it.
pub const RECEIVER: &str = "10.99.0.20";
/// Another address of the namespace, that the server is never allowed to reach.
pub const ELSEWHERE: &str = "10.99.0.21";
/// A name of the receiver, which a test resolves through a fake DNS server.
pub const NAME: &str = "hooks.test";
/// The addresses a test of the sink adds to its namespace.
pub const ADDRESSES: [&str; 2] = [RECEIVER, ELSEWHERE];
/// The variable that holds the signing secret.
pub const SECRET_VARIABLE: &str = "OXT_NOTIFY_SECRET";
/// The signing secret.
pub const SECRET: &str = "sink-secret-7f3c9a1e5b2d4f6081a3c5e7f9b1d3e5";

pub struct Sink {
    pub ca: TestCa,
    pub receiver: Receiver,
    ca_file: PathBuf,
}

impl Sink {
    /// A receiver at [`RECEIVER`], also named [`NAME`], answering 200.
    pub fn start(name: &str) -> Self {
        let ca = TestCa::new();
        let ca_file = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{name}-sink-ca-{}.pem", std::process::id()));
        std::fs::write(&ca_file, ca.pem()).expect("CA file");
        let receiver = Receiver::start(
            format!("{RECEIVER}:443").parse().expect("address"),
            &ca,
            &[RECEIVER, NAME],
        );
        Self {
            ca,
            receiver,
            ca_file,
        }
    }

    /// The `[notify]` section that names `url` and lets calls reach `ranges`, with `extra`
    /// keys.
    pub fn section(&self, url: &str, ranges: &[&str], extra: &str) -> String {
        let ranges: Vec<String> = ranges.iter().map(|range| format!("\"{range}\"")).collect();
        format!(
            "[notify]\nurl = \"{url}\"\nsecret_env = \"{SECRET_VARIABLE}\"\n\
             allowed_private_ranges = [{}]\nextra_ca_file = \"{}\"\n{extra}\n",
            ranges.join(", "),
            self.ca_file.display()
        )
    }

    /// `options` with a `[notify]` section for the receiver and the secret in the environment.
    pub fn options(&self, options: Options) -> Options {
        let url = format!("https://{RECEIVER}/hooks/cache");
        self.options_with(
            &self.section(&url, &[&format!("{RECEIVER}/32")], ""),
            options,
        )
    }

    /// `options` with the `[notify]` section `section` and the secret in the environment.
    pub fn options_with(&self, section: &str, mut options: Options) -> Options {
        let extra = format!("{}\n{section}", options.extra);
        options.extra = Box::leak(extra.into_boxed_str());
        options.env.push((SECRET_VARIABLE, SECRET.to_owned()));
        options
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.ca_file);
    }
}
