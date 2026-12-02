//! The authorization code grant with PKCE and a loopback redirect (RFC 8252), for a person at
//! a machine with a browser: it carries a `nonce`, so a sign-in can vouch for one device.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use url::Url;

use super::LoginError;
use super::discovery::read_capped;

/// How long the person has to finish signing in.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Connections the loopback listener reads before it gives up on a callback.
const MAX_CONNECTIONS: u32 = 16;
/// Largest request head the loopback listener reads.
const MAX_HEAD_BYTES: usize = 8 * 1024;
const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);
const CALLBACK_PATH: &str = "/callback";
const DONE_PAGE: &str =
    "<!doctype html><title>oxabl-cache</title><p>Signed in. You can close this tab.</p>";

/// What a browser sign-in needs from the caller.
pub(super) struct Request<'a> {
    pub authorization: &'a Url,
    pub token: &'a Url,
    pub client_id: &'a str,
    pub nonce: &'a str,
}

#[derive(Deserialize)]
struct Tokens {
    id_token: Option<String>,
}

fn random_text(bytes: usize) -> Result<String, LoginError> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).map_err(|_| LoginError::Protocol("no randomness"))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

fn authorization_url(request: &Request<'_>, redirect: &str, state: &str, challenge: &str) -> Url {
    let mut url = request.authorization.clone();
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", request.client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("scope", "openid profile email")
        .append_pair("state", state)
        .append_pair("nonce", request.nonce)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");
    url
}

/// The `code` of the first request to the callback path that carries the expected `state`.
async fn read_callback(stream: &mut TcpStream, state: &str) -> Option<Result<String, LoginError>> {
    let mut head = Vec::with_capacity(1024);
    let mut buffer = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 || head.len() + read > MAX_HEAD_BYTES {
            return None;
        }
        head.extend_from_slice(&buffer[..read]);
    }
    let line = std::str::from_utf8(&head).ok()?.lines().next()?.to_owned();
    let mut parts = line.split(' ');
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
        return None;
    };
    let url = Url::parse(&format!("http://loopback{target}")).ok()?;
    if url.path() != CALLBACK_PATH {
        return None;
    }
    let value = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    let answer = if value("state").as_deref() != Some(state) {
        Err(LoginError::Protocol(
            "the callback's state is not this sign-in's",
        ))
    } else if value("error").as_deref() == Some("access_denied") {
        Err(LoginError::Denied)
    } else {
        value("code").ok_or(LoginError::Protocol("the callback carries no code"))
    };
    let page = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{DONE_PAGE}",
        DONE_PAGE.len()
    );
    let _ = stream.write_all(page.as_bytes()).await;
    Some(answer)
}

async fn await_code(listener: &TcpListener, state: &str) -> Result<String, LoginError> {
    let deadline = Instant::now() + SIGN_IN_TIMEOUT;
    for _ in 0..MAX_CONNECTIONS {
        let accepted = tokio::time::timeout_at(deadline, listener.accept())
            .await
            .map_err(|_| LoginError::Expired)?;
        let Ok((mut stream, _)) = accepted else {
            continue;
        };
        if let Some(answer) = read_callback(&mut stream, state).await {
            return answer;
        }
    }
    Err(LoginError::Protocol("no callback arrived"))
}

/// Opens the authorization page with `open`, waits for the redirect to the loopback
/// listener, and redeems the code with the PKCE verifier for an ID token.
pub(super) async fn sign_in(
    http: &Client,
    request: Request<'_>,
    open: &dyn Fn(&str),
) -> Result<String, LoginError> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| LoginError::Protocol("no loopback port for the sign-in"))?;
    let port = listener
        .local_addr()
        .map_err(|_| LoginError::Protocol("no loopback port for the sign-in"))?
        .port();
    let redirect = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
    let (state, verifier) = (random_text(16)?, random_text(32)?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    open(authorization_url(&request, &redirect, &state, &challenge).as_str());
    let code = await_code(&listener, &state).await?;
    let response = http
        .post(request.token.clone())
        .timeout(TOKEN_TIMEOUT)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("client_id", request.client_id),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|e| LoginError::unreachable(&e))?;
    if !response.status().is_success() {
        return Err(LoginError::Protocol("the issuer refused the code"));
    }
    let tokens: Tokens = serde_json::from_slice(&read_capped(response).await?)
        .map_err(|_| LoginError::Protocol("the token answer is not valid"))?;
    tokens
        .id_token
        .ok_or(LoginError::Protocol("the issuer returned no ID token"))
}
