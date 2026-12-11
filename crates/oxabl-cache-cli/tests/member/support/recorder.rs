//! A server that is not the one a session belongs to: it records every request it receives and
//! answers each with 401, as a server that does not know the bearer would.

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
                seen.lock()
                    .expect("recorder lock")
                    .push(String::from_utf8_lossy(&read).into_owned());
                let body = r#"{"error":{"code":"unauthenticated"}}"#;
                let _ = client.write_all(
                    format!(
                        "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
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
