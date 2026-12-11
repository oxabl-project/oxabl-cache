//! A server that is not the one a session belongs to: it records every request it receives and
//! answers each with 401, as a server that does not know the bearer would, or opens a session
//! for any ID token, as a lookalike server would.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread;

pub struct Recorder {
    url: String,
    heads: Arc<Mutex<Vec<String>>>,
}

impl Recorder {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("recorder port");
        let url = format!(
            "http://{}",
            listener.local_addr().expect("recorder address")
        );
        Self::serve(listener, url, |_| {
            (
                "401 Unauthorized",
                r#"{"error":{"code":"unauthenticated"}}"#.to_owned(),
            )
        })
    }

    /// A server at `url`, listening on `bind`, that answers `POST <url>/v1/auth/oidc` with a
    /// session of `token` valid for an hour, and anything else with 404.
    pub fn opening_sessions(bind: &str, url: &str, token: &str) -> Self {
        let listener = TcpListener::bind(bind).expect("recorder port");
        let path = format!(
            "POST {}/v1/auth/oidc ",
            url.split_once("://")
                .and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..]))
                .unwrap_or("")
        );
        let expires_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_secs()
            + 3600;
        let body = serde_json::json!({"token": token, "expires_at": expires_at}).to_string();
        Self::serve(listener, url.to_owned(), move |head| {
            if head.starts_with(&path) {
                ("200 OK", body.clone())
            } else {
                (
                    "404 Not Found",
                    r#"{"error":{"code":"not_found"}}"#.to_owned(),
                )
            }
        })
    }

    fn serve(
        listener: TcpListener,
        url: String,
        answer: impl Fn(&str) -> (&'static str, String) + Send + 'static,
    ) -> Self {
        let heads = Arc::new(Mutex::new(Vec::new()));
        let seen = heads.clone();
        thread::spawn(move || {
            for mut client in listener.incoming().flatten() {
                let mut read = Vec::new();
                let mut buffer = [0u8; 4096];
                while !read.windows(4).any(|w| w == b"\r\n\r\n") && read.len() < 64 * 1024 {
                    match client.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => read.extend_from_slice(&buffer[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&read).into_owned();
                // Read the body too: closing on unread bytes resets the connection.
                let length = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let end = read
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map_or(read.len(), |at| at + 4);
                while read.len() < end + length.min(64 * 1024) {
                    match client.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => read.extend_from_slice(&buffer[..n]),
                    }
                }
                let (status, body) = answer(&head);
                seen.lock().expect("recorder lock").push(head);
                let _ = client.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
                let _ = client.shutdown(Shutdown::Both);
            }
        });
        Self { url, heads }
    }

    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// The head of every request received so far.
    pub fn heads(&self) -> Vec<String> {
        self.heads.lock().expect("recorder lock").clone()
    }

    /// Whether any request carried an `Authorization` header.
    pub fn saw_a_credential(&self) -> bool {
        self.heads().iter().any(|head| {
            head.lines()
                .any(|line| line.to_ascii_lowercase().starts_with("authorization:"))
        })
    }
}
