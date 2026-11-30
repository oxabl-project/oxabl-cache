import {
  asObject,
  type Decoder,
  field,
  nullable,
  parseJson,
  string,
  wholeNumber,
} from "./decode.ts";
import { tenantId } from "./ids.ts";
import { PENDING_SIGNIN_AGE_SECONDS_MAX } from "./limits.ts";
import { ok } from "./result.ts";
import { decodeGrants, type Grant } from "./protocol.ts";

const SESSION_KEY = "oxabl-cache.session";
const PENDING_KEY = "oxabl-cache.signin";
const TENANT_KEY = "oxabl-cache.tenant";

/** The cache session token of this tab. It lives in `sessionStorage` and nowhere else. */
export interface Session {
  readonly token: string;
  readonly expiresAtSeconds: number;
  readonly tenant: string;
  readonly grants: readonly Grant[];
}

/** What the callback page needs to finish a sign-in begun on the home page. */
export interface PendingSignIn {
  readonly state: string;
  readonly nonce: string;
  readonly verifier: string;
  readonly tenant: string;
  /** The tenant the dashboard's address named, or `null` on a single-tenant server. */
  readonly tenantRequested: string | null;
  readonly issuer: string;
  readonly clientId: string;
  readonly redirectUri: string;
  readonly tokenEndpoint: string;
  readonly startedAtSeconds: number;
}

function loadWith<T>(storage: Storage, key: string, decoder: Decoder<T>): T | null {
  const text = storage.getItem(key);
  if (text === null) {
    return null;
  }
  const json = parseJson(text);
  const decoded = json.ok ? decoder(json.value, "$") : json;
  if (!decoded.ok) {
    storage.removeItem(key);
    return null;
  }
  return decoded.value;
}

const sessionOf: Decoder<Session> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const token = field(source.value, "token", string, path);
  const expiresAtSeconds = field(source.value, "expiresAtSeconds", wholeNumber, path);
  const tenant = field(source.value, "tenant", tenantId, path);
  const grants = field(source.value, "grants", decodeGrants, path);
  if (!token.ok) {
    return token;
  }
  if (!expiresAtSeconds.ok) {
    return expiresAtSeconds;
  }
  if (!tenant.ok) {
    return tenant;
  }
  if (!grants.ok) {
    return grants;
  }
  return ok({
    token: token.value,
    expiresAtSeconds: expiresAtSeconds.value,
    tenant: tenant.value,
    grants: grants.value,
  });
};

const pendingOf: Decoder<PendingSignIn> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const state = field(source.value, "state", string, path);
  const nonce = field(source.value, "nonce", string, path);
  const verifier = field(source.value, "verifier", string, path);
  const tenant = field(source.value, "tenant", tenantId, path);
  const tenantRequested = field(source.value, "tenantRequested", nullable(tenantId), path);
  const issuer = field(source.value, "issuer", string, path);
  const clientId = field(source.value, "clientId", string, path);
  const redirectUri = field(source.value, "redirectUri", string, path);
  const tokenEndpoint = field(source.value, "tokenEndpoint", string, path);
  const startedAtSeconds = field(source.value, "startedAtSeconds", wholeNumber, path);
  if (!state.ok) {
    return state;
  }
  if (!nonce.ok) {
    return nonce;
  }
  if (!verifier.ok) {
    return verifier;
  }
  if (!tenant.ok) {
    return tenant;
  }
  if (!tenantRequested.ok) {
    return tenantRequested;
  }
  if (!issuer.ok) {
    return issuer;
  }
  if (!clientId.ok) {
    return clientId;
  }
  if (!redirectUri.ok) {
    return redirectUri;
  }
  if (!tokenEndpoint.ok) {
    return tokenEndpoint;
  }
  if (!startedAtSeconds.ok) {
    return startedAtSeconds;
  }
  return ok({
    state: state.value,
    nonce: nonce.value,
    verifier: verifier.value,
    tenant: tenant.value,
    tenantRequested: tenantRequested.value,
    issuer: issuer.value,
    clientId: clientId.value,
    redirectUri: redirectUri.value,
    tokenEndpoint: tokenEndpoint.value,
    startedAtSeconds: startedAtSeconds.value,
  });
};

/** The stored session, or `null` when there is none, it is malformed or it has expired. */
export function loadSession(storage: Storage, nowSeconds: number): Session | null {
  const session = loadWith(storage, SESSION_KEY, sessionOf);
  if (session === null) {
    return null;
  }
  if (session.expiresAtSeconds <= nowSeconds) {
    storage.removeItem(SESSION_KEY);
    return null;
  }
  return session;
}

export function saveSession(storage: Storage, session: Session): void {
  storage.setItem(SESSION_KEY, JSON.stringify(session));
}

/** Keeps the tenant of an explicit sign-in, or forgets it after a single-tenant one. */
export function rememberTenant(storage: Storage, tenant: string | null): void {
  if (tenant === null) {
    storage.removeItem(TENANT_KEY);
  } else {
    storage.setItem(TENANT_KEY, tenant);
  }
}

export function dropSession(storage: Storage): void {
  storage.removeItem(SESSION_KEY);
}

/** The tenant of the last explicit sign-in, so the page after an expiry keeps its `?tenant=`. */
export function rememberedTenant(storage: Storage): string | null {
  const text = storage.getItem(TENANT_KEY);
  return text !== null && tenantId(text, "$").ok ? text : null;
}

export function savePendingSignIn(storage: Storage, pending: PendingSignIn): void {
  storage.setItem(PENDING_KEY, JSON.stringify(pending));
}

/** Returns the pending sign-in and removes it, so a callback URL works once. */
export function takePendingSignIn(storage: Storage, nowSeconds: number): PendingSignIn | null {
  const pending = loadWith(storage, PENDING_KEY, pendingOf);
  storage.removeItem(PENDING_KEY);
  if (pending === null) {
    return null;
  }
  return nowSeconds - pending.startedAtSeconds <= PENDING_SIGNIN_AGE_SECONDS_MAX ? pending : null;
}
