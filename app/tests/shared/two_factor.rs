//! Two-factor sign-in as a test drives it: an authenticator app of its own (RFC 6238, written
//! here apart from the app's), and an account with it turned on.

#![allow(dead_code)]

use app::models::User;
use hmac::{Hmac, KeyInit, Mac};
use laravel::model::update;
use sha1::Sha1;

/// A key that no other value of a test holds, in base32: 32 characters, long enough to mean a
/// leak when a page or a log carries it.
pub const SECRET: &str = "FAKEKEYFORTESTSONLYQQQQQQQQQQQQQ";

fn decode(base32: &str) -> Vec<u8> {
    const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut bits, mut count, mut bytes) = (0u64, 0u32, Vec::new());
    for char in base32.chars().filter(|char| !char.is_whitespace()) {
        let value = ALPHABET.find(char.to_ascii_uppercase()).expect("a base32 character");
        bits = (bits << 5) | value as u64;
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    bytes
}

/// The six-digit code an authenticator app shows for `secret` at `step`.
pub fn code_at(secret: &str, step: i64) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(&decode(secret)).expect("any key");
    mac.update(&(step as u64).to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let value = u32::from_be_bytes(digest[offset..offset + 4].try_into().expect("four bytes")) & 0x7fff_ffff;
    format!("{:06}", value % 1_000_000)
}

/// The step of the app's clock now.
pub fn step_now() -> i64 {
    laravel::now().timestamp().as_second().div_euclid(30)
}

/// The code the app shows now.
pub fn code_now(secret: &str) -> String {
    code_at(secret, step_now())
}

/// Turns two-factor sign-in on for `user` with [`SECRET`], as a finished setup leaves it.
pub async fn turned_on(user: &User) -> User {
    update!(User::query().filter(User::id.eq(user.id)) {
        two_factor_secret: Some(SECRET),
        two_factor_enabled_at: Some(laravel::now()),
    })
    .await
    .expect("two-factor sign-in on");

    User::find_or_fail(user.id).await.expect("the account")
}
