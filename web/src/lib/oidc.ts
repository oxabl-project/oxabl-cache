import { asObject, field, parseJson, string } from "./decode.ts";
import { ID_TOKEN_CHARS_MAX, REQUEST_TIMEOUT_MS, RESPONSE_BYTES_MAX } from "./limits.ts";
import { err, ok, type Result } from "./result.ts";

const PKCE_VERIFIER_BYTES = 32;
const STATE_BYTES = 16;
const NONCE_BYTES = 16;

/** A sign-in step that failed, with words for the person who sees it. */
export interface SignInError {
  readonly message: string;
}

export interface Discovery {
  readonly authorizationEndpoint: string;
  readonly tokenEndpoint: string;
}

export interface AuthorizationRequest {
  readonly authorizationEndpoint: string;
  readonly clientId: string;
  readonly redirectUri: string;
  readonly scopes: readonly string[];
  readonly state: string;
  readonly nonce: string;
  readonly challenge: string;
}

function fail(message: string): Result<never, SignInError> {
  return err({ message });
}

export function base64UrlEncode(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) {
    binary += String.fromCodePoint(byte);
  }
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

function randomBase64Url(byteCount: number): string {
  const bytes = new Uint8Array(byteCount);
  crypto.getRandomValues(bytes);
  return base64UrlEncode(bytes);
}

export function newVerifier(): string {
  return randomBase64Url(PKCE_VERIFIER_BYTES);
}

export function newState(): string {
  return randomBase64Url(STATE_BYTES);
}

export function newNonce(): string {
  return randomBase64Url(NONCE_BYTES);
}

/** The S256 code challenge of a PKCE verifier (RFC 7636). */
export async function challengeOf(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return base64UrlEncode(new Uint8Array(digest));
}

function isLoopback(url: URL): boolean {
  return url.hostname === "localhost" || url.hostname === "127.0.0.1" || url.hostname === "[::1]";
}

/** Endpoints must use TLS; plain HTTP is for a provider on this computer, as in a test. */
function isTransportSafe(url: URL): boolean {
  return url.protocol === "https:" || (url.protocol === "http:" && isLoopback(url));
}

function parseEndpoint(text: string): URL | null {
  const url = URL.parse(text);
  return url !== null && isTransportSafe(url) ? url : null;
}

interface TextRequest {
  readonly method: "GET" | "POST";
  readonly headers: Readonly<Record<string, string>>;
  readonly body?: string;
}

async function fetchText(url: string, request: TextRequest): Promise<Result<string, SignInError>> {
  const init: RequestInit = {
    method: request.method,
    headers: request.headers,
    cache: "no-store",
    credentials: "omit",
    referrerPolicy: "no-referrer",
    signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
  };
  if (request.body !== undefined) {
    init.body = request.body;
  }
  let response: Response;
  try {
    response = await fetch(url, init);
  } catch {
    return fail("The identity provider did not answer.");
  }
  const text = await response.text();
  if (text.length > RESPONSE_BYTES_MAX) {
    return fail("The identity provider's answer is too large.");
  }
  if (!response.ok) {
    return fail(`The identity provider answered ${String(response.status)}.`);
  }
  return ok(text);
}

/** Reads `<issuer>/.well-known/openid-configuration` and checks that it names the same issuer. */
export async function discover(issuer: string): Promise<Result<Discovery, SignInError>> {
  const issuerUrl = parseEndpoint(issuer);
  if (issuerUrl === null) {
    return fail("The configured issuer is not an https address.");
  }
  const location = `${issuer.replace(/\/+$/u, "")}/.well-known/openid-configuration`;
  const text = await fetchText(location, {
    method: "GET",
    headers: { accept: "application/json" },
  });
  if (!text.ok) {
    return text;
  }
  const json = parseJson(text.value);
  const document = json.ok ? asObject(json.value, "$") : json;
  if (!document.ok) {
    return fail("The identity provider's configuration is not a JSON object.");
  }
  const documentIssuer = field(document.value, "issuer", string, "$");
  const authorization = field(document.value, "authorization_endpoint", string, "$");
  const token = field(document.value, "token_endpoint", string, "$");
  if (!documentIssuer.ok || documentIssuer.value !== issuer) {
    return fail("The identity provider names a different issuer than the one configured.");
  }
  if (!authorization.ok || !token.ok) {
    return fail("The identity provider's configuration lacks an endpoint.");
  }
  if (parseEndpoint(authorization.value) === null || parseEndpoint(token.value) === null) {
    return fail("The identity provider's endpoints are not https addresses.");
  }
  return ok({ authorizationEndpoint: authorization.value, tokenEndpoint: token.value });
}

export function authorizationUrl(request: AuthorizationRequest): string {
  const url = new URL(request.authorizationEndpoint);
  url.searchParams.set("response_type", "code");
  url.searchParams.set("client_id", request.clientId);
  url.searchParams.set("redirect_uri", request.redirectUri);
  url.searchParams.set("scope", request.scopes.join(" "));
  url.searchParams.set("state", request.state);
  url.searchParams.set("nonce", request.nonce);
  url.searchParams.set("code_challenge", request.challenge);
  url.searchParams.set("code_challenge_method", "S256");
  return url.toString();
}

export interface CodeExchange {
  readonly tokenEndpoint: string;
  readonly clientId: string;
  readonly redirectUri: string;
  readonly code: string;
  readonly verifier: string;
}

/** Posts the authorization code with its PKCE verifier and returns the ID token. */
export async function exchangeCode(exchange: CodeExchange): Promise<Result<string, SignInError>> {
  const form = new URLSearchParams({
    grant_type: "authorization_code",
    code: exchange.code,
    redirect_uri: exchange.redirectUri,
    client_id: exchange.clientId,
    code_verifier: exchange.verifier,
  });
  const text = await fetchText(exchange.tokenEndpoint, {
    method: "POST",
    headers: { accept: "application/json", "content-type": "application/x-www-form-urlencoded" },
    body: form.toString(),
  });
  if (!text.ok) {
    return text;
  }
  const json = parseJson(text.value);
  const body = json.ok ? asObject(json.value, "$") : json;
  const idToken = body.ok ? field(body.value, "id_token", string, "$") : body;
  if (!idToken.ok || idToken.value.length > ID_TOKEN_CHARS_MAX) {
    return fail("The identity provider returned no usable ID token.");
  }
  return ok(idToken.value);
}

function decodeBase64Url(text: string): Uint8Array | null {
  if (!/^[A-Za-z0-9_-]+$/u.test(text)) {
    return null;
  }
  const padded = text
    .replaceAll("-", "+")
    .replaceAll("_", "/")
    .padEnd(Math.ceil(text.length / 4) * 4, "=");
  try {
    return Uint8Array.from(atob(padded), (character) => character.codePointAt(0) ?? 0);
  } catch {
    return null;
  }
}

/**
 * Reads the `nonce` claim from an ID token's payload. The signature is not checked here: the
 * cache server verifies it when the token is exchanged.
 */
export function nonceClaim(idToken: string): string | null {
  const parts = idToken.split(".");
  const payload = parts.length === 3 ? parts[1] : undefined;
  const bytes = payload === undefined ? null : decodeBase64Url(payload);
  if (bytes === null) {
    return null;
  }
  const json = parseJson(new TextDecoder().decode(bytes));
  const claims = json.ok ? asObject(json.value, "$") : json;
  const nonce = claims.ok ? field(claims.value, "nonce", string, "$") : claims;
  return nonce.ok ? nonce.value : null;
}
