//! The app listens where a platform says: `PORT`, on IPv4 and IPv6, unless `SERVER_PORT` is set.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_oxabl-cache-app");
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// The app, with only the environment a platform would give it.
fn app(vars: &[(&str, &str)]) -> Command {
    let mut command = Command::new(APP);
    command
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("APP_ENV", "production")
        .env("APP_KEY", "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
        .env("APP_URL", "http://localhost")
        .envs(vars.iter().copied())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port()
}

/// The status line of `GET /up` at `address`, or `None` while nothing answers there.
fn up(address: SocketAddr) -> Option<String> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(200)).ok()?;
    stream
        .write_all(b"GET /up HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;

    answer.lines().next().map(str::to_owned)
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until_up(app: &mut Running, address: SocketAddr) -> String {
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        if let Some(status) = up(address) {
            return status;
        }
        assert!(app.0.try_wait().expect("the app's state").is_none(), "the app exited");
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("nothing answered on {address}");
}

#[test]
fn the_platforms_port_is_served_on_ipv4_and_ipv6() {
    let port = free_port();
    let mut running = Running(app(&[("PORT", &port.to_string())]).spawn().expect("the app starts"));

    let ipv4 = wait_until_up(&mut running, SocketAddr::from(([127, 0, 0, 1], port)));
    let ipv6 = up(SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], port)));

    assert_eq!(ipv4, "HTTP/1.1 200 OK");
    assert_eq!(ipv6.as_deref(), Some("HTTP/1.1 200 OK"));
}

#[test]
fn an_explicit_server_port_wins_over_the_platforms_port() {
    let (port, platform) = (free_port(), free_port());
    let mut running = Running(
        app(&[
            ("SERVER_HOST", "127.0.0.1"),
            ("SERVER_PORT", &port.to_string()),
            ("PORT", &platform.to_string()),
        ])
        .spawn()
        .expect("the app starts"),
    );

    assert_eq!(
        wait_until_up(&mut running, SocketAddr::from(([127, 0, 0, 1], port))),
        "HTTP/1.1 200 OK"
    );
    assert_eq!(up(SocketAddr::from(([127, 0, 0, 1], platform))), None);
}

/// The app's exit status and what it wrote to stderr, or `None` when it is still running after
/// the start timeout (then it is stopped).
fn exit_of(mut command: Command) -> Option<(Option<i32>, String)> {
    let mut running = Running(command.spawn().expect("the app starts"));
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        if let Some(status) = running.0.try_wait().expect("the app's state") {
            let mut stderr = String::new();
            running
                .0
                .stderr
                .take()
                .expect("piped stderr")
                .read_to_string(&mut stderr)
                .expect("stderr");
            return Some((status.code(), stderr));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

#[test]
fn a_port_that_is_not_a_port_stops_the_app_with_status_2() {
    for port in ["70000", "0", "http"] {
        let (code, stderr) =
            exit_of(app(&[("PORT", port)])).unwrap_or_else(|| panic!("PORT={port}: the app kept running"));

        assert_eq!(code, Some(2), "PORT={port}");
        assert!(
            stderr.contains("PORT must be a number from 1 to 65535"),
            "PORT={port}: {stderr}"
        );
    }
}
