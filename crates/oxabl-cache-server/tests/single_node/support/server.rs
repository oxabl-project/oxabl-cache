//! The real `oxabl-cache-server` binary on a fresh data directory.

use super::backend;
use super::http::{Response, request};
use super::objects::Objects;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The timers default to values a loaded machine cannot outrun; a test that waits for an
/// expiry shortens its own.
pub struct Options {
    pub grace: &'static str,
    pub lease: &'static str,
    pub interval: &'static str,
    pub url_lifetime: &'static str,
    pub shutdown_timeout: &'static str,
    pub extra: &'static str,
    pub tls: bool,
    /// Replaces the generated `[metadata] url`.
    pub metadata_url: Option<String>,
    /// Freezes the server's clock at the moment it starts.
    pub frozen_clock: bool,
    /// Runs the server's clock from this file: a UTC time, `YYYY-MM-DD hh:mm:ss`, which
    /// freezes the clock there until the test writes another.
    pub clock_file: Option<PathBuf>,
    /// Configures a claim hash key file, `claim.key`, which `init` creates.
    pub claim_key: bool,
    /// Environment variables of every run of the binary: `init`, `serve` and [`Server::cli`].
    pub env: Vec<(&'static str, String)>,
    /// Names every secret by a `*_env` variable instead of a `*_file`: the keys come from
    /// `keygen`, and the files the store or TLS would read are removed.
    pub secrets_from_env: bool,
    /// A subcommand run instead of `init`; its stdout is the operator token.
    pub instead_of_init: Option<Vec<&'static str>>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            grace: "35s",
            lease: "60s",
            interval: "200ms",
            url_lifetime: "30s",
            shutdown_timeout: "1s",
            extra: "",
            tls: false,
            metadata_url: None,
            frozen_clock: false,
            clock_file: None,
            claim_key: false,
            env: Vec::new(),
            secrets_from_env: false,
            instead_of_init: None,
        }
    }
}

pub struct Server {
    child: Option<Child>,
    pub public: String,
    pub admin: String,
    pub metrics: String,
    pub public_url: String,
    pub dir: PathBuf,
    pub objects: Objects,
    pub operator: String,
    config: PathBuf,
    env: Vec<(String, String)>,
    /// The values of the secrets [`Options::secrets_from_env`] put into the environment.
    pub secrets: Vec<String>,
    runs: u32,
    frozen_clock: bool,
    clock_file: Option<PathBuf>,
}

const BIN: &str = env!("CARGO_BIN_EXE_oxabl-cache-server");

fn config_text(dir: &Path, metadata_url: &str, objects: &Objects, options: &Options) -> String {
    let store = objects.section(dir);
    let dir = dir.display();
    let claim = if options.claim_key {
        format!("claim_hash_key_file = \"{dir}/claim.key\"\n")
    } else {
        String::new()
    };
    format!(
        "[server]\nlisten = \"127.0.0.1:0\"\nadmin_listen = \"127.0.0.1:0\"\n\
         metrics_listen = \"127.0.0.1:0\"\nurl_lifetime = \"{}\"\nshutdown_timeout = \"{}\"\n\
         [metadata]\nurl = \"{metadata_url}\"\n\
         {store}\
         [keys]\nurl_key_file = \"{dir}/url.key\"\n{claim}\
         [gc]\ngrace = \"{}\"\nlease = \"{}\"\ninterval = \"{}\"\n{}\n",
        options.url_lifetime,
        options.shutdown_timeout,
        options.grace,
        options.lease,
        options.interval,
        options.extra,
    ) + &if options.tls {
        format!("[tls]\ncert_file = \"{dir}/tls.crt\"\nkey_file = \"{dir}/tls.key\"\n")
    } else {
        String::new()
    }
}

/// A claim key or URL key as `keygen` prints it.
pub fn keygen() -> String {
    let output = Command::new(BIN).arg("keygen").output().expect("keygen");
    assert!(output.status.success(), "keygen failed");
    String::from_utf8(output.stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

/// Replaces the line `{key} = "…"` of `text` with `{key_env} = "{name}"` and returns the
/// replaced value.
fn swap_line(text: &mut String, key: &str, env_key: &str, name: &str) -> Option<String> {
    let prefix = format!("{key} = \"");
    let line = text
        .lines()
        .find(|line| line.starts_with(&prefix))?
        .to_owned();
    let value = line[prefix.len()..line.len() - 1].to_owned();
    *text = text.replace(&line, &format!("{env_key} = \"{name}\""));
    Some(value)
}

/// Moves every secret of the configuration `text` into environment variables: the
/// variables and their values. A Postgres URL gains a password, which a URL may carry
/// only from the environment, and `password_env` another one; the test cluster trusts
/// loopback and ignores both.
fn secrets_into_env(text: &mut String) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if swap_line(text, "url_key_file", "url_key_env", "OXT_URL_KEY").is_some() {
        env.push(("OXT_URL_KEY".to_owned(), keygen()));
    }
    if swap_line(
        text,
        "claim_hash_key_file",
        "claim_hash_key_env",
        "OXT_CLAIM_KEY",
    )
    .is_some()
    {
        env.push(("OXT_CLAIM_KEY".to_owned(), keygen()));
    }
    for (key, name) in [
        ("key_file", "OXT_TLS_KEY"),
        ("access_key_id_file", "OXT_S3_KEY_ID"),
        ("secret_access_key_file", "OXT_S3_SECRET"),
    ] {
        let env_key = key.replace("_file", "_env");
        if let Some(path) = swap_line(text, key, &env_key, name) {
            let value = fs::read_to_string(&path).expect("secret file");
            fs::remove_file(&path).expect("remove the secret file");
            env.push((name.to_owned(), value));
        }
    }
    let url = swap_line(text, "url", "url_env", "OXT_DATABASE_URL").expect("metadata url");
    let url = match url.strip_prefix("postgres://postgres@") {
        Some(rest) => {
            let password = format!("db-password-{}", std::process::id());
            *text = text.replace(
                "url_env = \"OXT_DATABASE_URL\"",
                "url_env = \"OXT_DATABASE_URL\"\npassword_env = \"OXT_DATABASE_PASSWORD\"",
            );
            env.push(("OXT_DATABASE_PASSWORD".to_owned(), password.clone()));
            format!("postgres://postgres:{password}-in-url@{rest}")
        }
        None => url,
    };
    env.push(("OXT_DATABASE_URL".to_owned(), url));
    env
}

impl Server {
    pub fn start(name: &str, options: Options) -> Self {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("data dir");
        let config = dir.join("server.toml");
        if options.tls {
            let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
                .expect("certificate");
            fs::write(dir.join("tls.crt"), issued.cert.pem()).expect("cert file");
            fs::write(dir.join("tls.key"), issued.signing_key.serialize_pem()).expect("key file");
        }
        let objects = Objects::open(crate::STORE, &dir);
        let metadata_url = options
            .metadata_url
            .clone()
            .unwrap_or_else(|| backend::metadata_url(&dir));
        let mut text = config_text(&dir, &metadata_url, &objects, &options);
        let mut env: Vec<(String, String)> = options
            .env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        let mut secrets = Vec::new();
        if options.secrets_from_env {
            for (name, value) in secrets_into_env(&mut text) {
                if !value.starts_with("sqlite://") {
                    secrets.push(value.clone());
                }
                env.push((name, value));
            }
        }
        fs::write(&config, text).expect("config");
        let first = options
            .instead_of_init
            .clone()
            .unwrap_or_else(|| vec!["init"]);
        let init = Command::new(BIN)
            .arg("-c")
            .arg(&config)
            .args(&first)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .output()
            .expect("init");
        assert!(
            init.status.success(),
            "{first:?} failed: {}",
            String::from_utf8_lossy(&init.stderr)
        );
        let operator = String::from_utf8(init.stdout)
            .expect("utf8")
            .trim()
            .to_owned();
        let mut server = Self {
            child: None,
            public: String::new(),
            admin: String::new(),
            metrics: String::new(),
            public_url: String::new(),
            dir,
            objects,
            operator,
            config,
            env,
            secrets,
            runs: 0,
            frozen_clock: options.frozen_clock,
            clock_file: options.clock_file,
        };
        server.spawn();
        server
    }

    fn stderr_path(&self, run: u32) -> PathBuf {
        self.dir.join(format!("stderr-{run}.log"))
    }

    fn spawn(&mut self) {
        self.runs += 1;
        let stderr = File::create(self.stderr_path(self.runs)).expect("stderr file");
        let mut command = Command::new(BIN);
        command
            .arg("-c")
            .arg(&self.config)
            .arg("serve")
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .process_group(0)
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr));
        if self.frozen_clock {
            command.envs(oxabl_cache_e2e::faketime::environment(
                &oxabl_cache_e2e::faketime::frozen_now(),
            ));
        }
        if let Some(file) = &self.clock_file {
            command
                .envs(oxabl_cache_e2e::faketime::adjustable(file))
                .env("TZ", "UTC");
        }
        let mut child = command.spawn().expect("spawn server");
        let stdout = child.stdout.take().expect("stdout");
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut lines = BufReader::new(stdout).lines();
            if let Some(Ok(line)) = lines.next() {
                let _ = sender.send(line);
            }
            for _ in lines {}
        });
        let line = receiver
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("no ready line; stderr: {}", self.stderr()));
        let ready: Value = serde_json::from_str(&line).expect("ready line is JSON");
        let ready = &ready["ready"];
        self.public = ready["listen"].as_str().expect("listen").to_owned();
        self.admin = ready["admin_listen"].as_str().expect("admin").to_owned();
        self.metrics = ready["metrics_listen"]
            .as_str()
            .expect("metrics")
            .to_owned();
        self.public_url = ready["public_url"].as_str().expect("public_url").to_owned();
        self.child = Some(child);
    }

    /// Runs another subcommand of the binary on this server's configuration.
    pub fn cli(&self, args: &[&str]) -> std::process::Output {
        Command::new(BIN)
            .arg("-c")
            .arg(&self.config)
            .args(args)
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .output()
            .expect("run subcommand")
    }

    /// The value of an environment variable the runs get.
    pub fn env_value(&self, name: &str) -> Option<String> {
        self.env
            .iter()
            .find(|(set, _)| set == name)
            .map(|(_, value)| value.clone())
    }

    /// Sets an environment variable of the next runs.
    pub fn set_env(&mut self, name: &str, value: &str) {
        self.env.retain(|(set, _)| set != name);
        self.env.push((name.to_owned(), value.to_owned()));
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().expect("running").id()
    }

    pub fn sigterm(&self) {
        let status = Command::new("kill")
            .args(["-TERM", &self.pid().to_string()])
            .status()
            .expect("kill");
        assert!(status.success());
    }

    pub fn wait_exit(&mut self, timeout: Duration) -> Option<ExitStatus> {
        let started = Instant::now();
        let child = self.child.as_mut()?;
        while started.elapsed() < timeout {
            if let Some(status) = child.try_wait().expect("wait") {
                self.child = None;
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    pub fn stop(&mut self) -> ExitStatus {
        self.sigterm();
        self.wait_exit(Duration::from_secs(20))
            .expect("the server exits after SIGTERM")
    }

    /// Kills the process without letting it shut down.
    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            child.kill().expect("kill");
            let _ = child.wait();
        }
    }

    pub fn restart(&mut self) {
        if self.child.is_some() {
            assert!(self.stop().success(), "graceful stop");
        }
        self.spawn();
    }

    /// Everything the server wrote to stderr, over every run.
    pub fn stderr(&self) -> String {
        (1..=self.runs)
            .filter_map(|run| fs::read_to_string(self.stderr_path(run)).ok())
            .collect()
    }

    pub fn admin_call(&self, method: &str, path: &str, body: Option<&Value>) -> Response {
        call(&self.admin, &self.operator, method, path, body)
    }

    pub fn create_tenant(&self, name: &str, extra: Value) -> String {
        let mut body = json!({"name": name});
        if let (Some(fields), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            fields.extend(extra.clone());
        }
        let created = self.admin_call("POST", "/admin/v1/tenants", Some(&body));
        assert_eq!(
            created.status,
            201,
            "{}",
            String::from_utf8_lossy(&created.body)
        );
        created.json()["id"].as_str().expect("id").to_owned()
    }

    pub fn tenant_admin(&self, tenant: &str) -> Client {
        let path = format!("/admin/v1/tenants/{tenant}/tokens");
        let created = self.admin_call("POST", &path, Some(&json!({"name": "admin"})));
        assert_eq!(
            created.status,
            201,
            "{}",
            String::from_utf8_lossy(&created.body)
        );
        Client {
            addr: self.public.clone(),
            token: created.json()["token"].as_str().expect("token").to_owned(),
        }
    }

    pub fn metrics_text(&self) -> String {
        let page = request(&self.metrics, "GET", "/metrics", &[], b"");
        assert_eq!(page.status, 200);
        String::from_utf8(page.body).expect("utf8")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if std::env::var_os("OXCACHE_KEEP_TEST_DIRS").is_none() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

pub fn call(addr: &str, token: &str, method: &str, path: &str, body: Option<&Value>) -> Response {
    let bytes = body.map(Value::to_string).unwrap_or_default();
    let mut headers = vec![("Authorization", format!("Bearer {token}"))];
    if body.is_some() {
        headers.push(("Content-Type", "application/json".to_owned()));
    }
    request(addr, method, path, &headers, bytes.as_bytes())
}

/// A caller of the public API with a bearer token.
#[derive(Clone)]
pub struct Client {
    pub addr: String,
    pub token: String,
}

impl Client {
    pub fn json(&self, method: &str, path: &str, body: Option<&Value>) -> Response {
        call(&self.addr, &self.token, method, path, body)
    }

    pub fn binary(&self, method: &str, path: &str, body: &[u8]) -> Response {
        request(
            &self.addr,
            method,
            path,
            &[
                ("Authorization", format!("Bearer {}", self.token)),
                ("Content-Type", "application/vnd.oxabl-cache.v1".to_owned()),
            ],
            body,
        )
    }

    pub fn with_token(&self, token: &str) -> Self {
        Self {
            addr: self.addr.clone(),
            token: token.to_owned(),
        }
    }
}
