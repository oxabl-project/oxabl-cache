//! A server of an older release, as the client sees it: a TCP proxy in front of the real server
//! that answers some requests itself, with the answers that release gave, and forwards the rest.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

/// An answer the older release gives to `method` on a path that starts with `path`.
#[derive(Clone)]
pub struct Canned {
    pub method: &'static str,
    pub path: String,
    pub status: u16,
    pub body: String,
}

pub struct OlderServer {
    address: SocketAddr,
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Status",
    }
}

/// The request head, and any body bytes read with it.
fn read_head(client: &mut TcpStream) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut read = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        if let Some(end) = read.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = read.split_off(end + 4);
            return Some((read, rest));
        }
        let n = client.read(&mut buffer).ok()?;
        if n == 0 || read.len() > 64 * 1024 {
            return None;
        }
        read.extend_from_slice(&buffer[..n]);
    }
}

/// Forwards one request with `Connection: close`, so that the client opens a new connection
/// for its next request and each request is matched against the canned answers.
fn forward(mut client: TcpStream, upstream: SocketAddr, head: &[u8], rest: &[u8]) {
    let Ok(mut server) = TcpStream::connect(upstream) else {
        return;
    };
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let mut rewritten = format!("{}\r\nConnection: close\r\n", lines.next().unwrap_or(""));
    for line in lines.filter(|line| !line.is_empty()) {
        if !line.to_ascii_lowercase().starts_with("connection:") {
            rewritten.push_str(line);
            rewritten.push_str("\r\n");
        }
    }
    rewritten.push_str("\r\n");
    if server.write_all(rewritten.as_bytes()).is_err() || server.write_all(rest).is_err() {
        return;
    }
    let (Ok(mut from_client), Ok(mut to_server)) = (client.try_clone(), server.try_clone()) else {
        return;
    };
    thread::spawn(move || {
        let mut buffer = [0u8; 16 * 1024];
        while let Ok(n) = from_client.read(&mut buffer) {
            if n == 0 || to_server.write_all(&buffer[..n]).is_err() {
                break;
            }
        }
    });
    let mut buffer = [0u8; 16 * 1024];
    while let Ok(n) = server.read(&mut buffer) {
        if n == 0 || client.write_all(&buffer[..n]).is_err() {
            break;
        }
    }
    let _ = client.shutdown(Shutdown::Both);
    let _ = server.shutdown(Shutdown::Both);
}

fn serve(mut client: TcpStream, upstream: SocketAddr, canned: &[Canned]) {
    let Some((head, rest)) = read_head(&mut client) else {
        return;
    };
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut line = text.lines().next().unwrap_or("").split(' ');
    let (method, path) = (line.next().unwrap_or(""), line.next().unwrap_or(""));
    match canned
        .iter()
        .find(|answer| answer.method == method && path.starts_with(&answer.path))
    {
        Some(answer) => {
            let reply = format!(
                "HTTP/1.1 {} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                answer.status,
                reason(answer.status),
                answer.body.len(),
                answer.body
            );
            let _ = client.write_all(reply.as_bytes());
            let _ = client.shutdown(Shutdown::Both);
        }
        None => forward(client, upstream, &head, &rest),
    }
}

impl OlderServer {
    /// Answers `canned` itself and forwards every other request to `upstream`.
    pub fn start(upstream: &str, canned: Vec<Canned>) -> Self {
        let upstream: SocketAddr = upstream.parse().expect("upstream address");
        let listener = TcpListener::bind("127.0.0.1:0").expect("proxy port");
        let address = listener.local_addr().expect("proxy address");
        let canned = Arc::new(canned);
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let canned = canned.clone();
                thread::spawn(move || serve(client, upstream, &canned));
            }
        });
        Self { address }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }
}
