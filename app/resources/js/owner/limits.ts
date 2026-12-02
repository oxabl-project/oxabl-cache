/** Every bound of the owner module, in one place. */
export const OWNER_CALL_TIMEOUT_MS = 60_000;
export const OWNER_MESSAGE_BYTES_MAX = 1024 * 1024;
export const OWNER_FAILURE_CHARS_MAX = 300;
export const REQUEST_TIMEOUT_MS = 15_000;
/** The largest answer of an owner route: a 1 MiB roster in base64, with room to spare. */
export const RESPONSE_BYTES_MAX = 2 * 1024 * 1024;
export const ISSUER_DOCUMENT_BYTES_MAX = 256 * 1024;
export const ROSTER_ATTEMPTS_MAX = 2;
export const LABEL_CHARS_MAX = 64;
export const CACHE_TOML_BYTES_MAX = 16 * 1024;
