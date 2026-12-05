//! TOTP (RFC 6238) as authenticator apps run it: HMAC-SHA-1, six digits, 30-second steps. Also
//! the base32 of the key, the recovery codes' form, and the key's QR code as SVG.

use std::fmt::Write as _;

use hmac::{Hmac, KeyInit, Mac};
use qrcodegen::{QrCode, QrCodeEcc};
use sha1::Sha1;
use sha2::{Digest, Sha256};

/// The length of a step, in seconds.
pub const STEP_SECONDS: i64 = 30;
/// The digits of a code.
pub const DIGITS: usize = 6;
/// The steps accepted on either side of the current one, for a phone whose clock is a little off.
pub const WINDOW_STEPS: i64 = 1;
/// The bytes of a new key: 160 bits, as RFC 4226 recommends for HMAC-SHA-1.
const SECRET_BYTES: usize = 20;
/// The characters of a recovery code, before its hyphens: 100 bits.
const RECOVERY_CHARS: usize = 20;
const RECOVERY_GROUP: usize = 5;

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the operating system provides random bytes");
    bytes
}

/// A new key, in base32 without padding (32 characters).
pub fn new_secret() -> String {
    base32(&random_bytes::<SECRET_BYTES>())
}

/// RFC 4648 base32 without padding.
pub fn base32(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(5) * 8);
    for chunk in bytes.chunks(5) {
        let mut block = [0u8; 5];
        block[..chunk.len()].copy_from_slice(chunk);
        let bits = block.iter().fold(0u64, |bits, byte| (bits << 8) | u64::from(*byte));
        let chars = (chunk.len() * 8).div_ceil(5);
        for index in 0..chars {
            let shift = 35 - 5 * index;
            text.push(char::from(
                BASE32[usize::try_from((bits >> shift) & 31).expect("five bits")],
            ));
        }
    }
    text
}

/// The bytes of RFC 4648 base32 text, without padding; `None` for any other character.
pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 5 / 8);
    let (mut bits, mut count) = (0u32, 0u32);
    for char in text.bytes() {
        let value = BASE32.iter().position(|known| *known == char.to_ascii_uppercase())?;
        bits = (bits << 5) | u32::try_from(value).expect("below 32");
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).expect("eight bits"));
        }
    }
    Some(bytes)
}

/// The step that holds the Unix time `seconds`.
pub fn step_at(seconds: i64) -> i64 {
    seconds.div_euclid(STEP_SECONDS)
}

/// The code of `step` under `key` (RFC 4226's dynamic truncation, six digits).
pub fn code(key: &[u8], step: i64) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(&step.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[digest.len() - 1] & 0x0f);
    let value = u32::from_be_bytes([
        digest[offset],
        digest[offset + 1],
        digest[offset + 2],
        digest[offset + 3],
    ]) & 0x7fff_ffff;

    format!("{:06}", value % 1_000_000)
}

/// The step within the window around `now` whose code is `typed`, if it is later than `after`.
/// Every step of the window is computed and compared in full, whatever matches.
pub fn matching_step(key: &[u8], typed: &str, now: i64, after: Option<i64>) -> Option<i64> {
    let mut found = None;
    for step in (now - WINDOW_STEPS)..=(now + WINDOW_STEPS) {
        let same = equal(code(key, step).as_bytes(), typed.as_bytes());
        if same && after.is_none_or(|after| step > after) && found.is_none() {
            found = Some(step);
        }
    }
    found
}

fn equal(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && left.iter().zip(right).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

/// Whether `typed` has the form of an app's code: six digits, spaces ignored.
pub fn as_app_code(typed: &str) -> Option<String> {
    let digits: String = typed.chars().filter(|char| !char.is_whitespace()).collect();
    (digits.len() == DIGITS && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(digits)
}

/// A new recovery code as the person reads it: four groups of five, `abcde-fghij-klmno-pqrst`.
pub fn new_recovery_code() -> String {
    let bytes = random_bytes::<RECOVERY_CHARS>();
    let mut code = String::with_capacity(RECOVERY_CHARS + RECOVERY_CHARS / RECOVERY_GROUP);
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 && index % RECOVERY_GROUP == 0 {
            code.push('-');
        }
        code.push(char::from(BASE32[usize::from(byte & 31)].to_ascii_lowercase()));
    }
    code
}

/// The SHA-256 (hex) that a recovery code is stored as. Hyphens, spaces and case are ignored;
/// `None` for text that cannot be a recovery code.
pub fn recovery_hash(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|char| *char != '-' && !char.is_whitespace())
        .map(|char| char.to_ascii_uppercase())
        .collect();
    let valid = code.len() == RECOVERY_CHARS && code.bytes().all(|byte| BASE32.contains(&byte));
    valid.then(|| {
        Sha256::digest(code.to_ascii_lowercase().as_bytes())
            .iter()
            .fold(String::with_capacity(64), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            })
    })
}

/// The `otpauth://` address an authenticator app reads from the QR code.
pub fn otpauth_uri(issuer: &str, account: &str, secret: &str) -> String {
    let label = encode(&format!("{issuer}:{account}"));
    let issuer = encode(issuer);
    format!(
        "otpauth://totp/{label}?secret={secret}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period={STEP_SECONDS}"
    )
}

fn encode(text: &str) -> String {
    text.bytes()
        .fold(String::with_capacity(text.len()), |mut encoded, byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'@') {
                encoded.push(char::from(byte));
            } else {
                let _ = write!(encoded, "%{byte:02X}");
            }
            encoded
        })
}

/// `text` as a QR code in SVG: one path of dark squares on a light square, with the quiet zone
/// of four modules. No script, no style element and no style attribute.
pub fn qr_svg(text: &str) -> String {
    const BORDER: i32 = 4;
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).expect("an otpauth address fits in a QR code");
    let size = qr.size();
    let side = size + 2 * BORDER;
    let mut path = String::new();
    for y in 0..size {
        for x in 0..size {
            if qr.get_module(x, y) {
                let _ = write!(path, "M{},{}h1v1h-1z", x + BORDER, y + BORDER);
            }
        }
    }

    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" shape-rendering=\"crispEdges\">\
         <rect width=\"{side}\" height=\"{side}\" fill=\"#ffffff\"/><path d=\"{path}\" fill=\"#000000\"/></svg>"
    )
}
