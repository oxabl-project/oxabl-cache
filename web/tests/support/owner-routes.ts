import type { ServerResponse } from "node:http";
import { CACHE_MAIN } from "./data.ts";
import { type Call, sendError, sendJson } from "./http.ts";

const BINARY_TYPE = "application/vnd.oxabl-cache.v1";
const AGE_HEADER = "age-encryption.org/v1\n";
const VAULT_BYTES_MAX = 65_536;
const ROSTER_VERSION_OFFSET = 22;

export interface StoredVaultBytes {
  readonly version: number;
  readonly bytes: Buffer;
}

/** What the roster and vault routes of the fake cache server keep. */
export interface OwnerState {
  /** The roster as the server holds it, as `OXRS` bytes. `null` means none yet. */
  roster: Buffer | null;
  /** The caller's vault. */
  vault: StoredVaultBytes | null;
  /** How many roster PUTs answer a stale `If-Match` before one is accepted. */
  rosterConflicts: number;
  /** The status of a stale `If-Match`; the protocol says 412, and a client treats 409 alike. */
  staleStatus: number;
  rosterVersion: number;
  cacheAdmin: boolean;
}

/** The roster version inside `OXRS` bytes, or `null` when they are not a roster. */
export function rosterVersionOf(bytes: Buffer): number | null {
  if (bytes.length < ROSTER_VERSION_OFFSET + 8 || bytes.toString("latin1", 0, 4) !== "OXRS") {
    return null;
  }
  return Number(bytes.readBigUInt64BE(ROSTER_VERSION_OFFSET));
}

export function isOwnerRoute(pathname: string): boolean {
  return (
    pathname === `/v1/caches/${CACHE_MAIN}/roster` || pathname === `/v1/caches/${CACHE_MAIN}/vault`
  );
}

function putRoster(state: OwnerState, call: Call, response: ServerResponse): void {
  const current = state.roster === null ? 0 : (rosterVersionOf(state.roster) ?? 0);
  const ifMatch = call.headers["if-match"];
  const proposed = rosterVersionOf(call.rawBody);
  if (call.headers["content-type"] !== BINARY_TYPE) {
    sendError(response, 400, "bad_request", "the roster is sent as application/vnd.oxabl-cache.v1");
  } else if (ifMatch === undefined) {
    sendError(response, 400, "bad_request", "If-Match is required");
  } else if (state.rosterConflicts > 0 || ifMatch !== `"v${String(current)}"`) {
    state.rosterConflicts = Math.max(0, state.rosterConflicts - 1);
    sendError(response, state.staleStatus, "precondition_failed", "the roster changed");
  } else if (proposed === current + 1) {
    state.roster = call.rawBody;
    state.rosterVersion = current + 1;
    response.writeHead(204).end();
  } else {
    sendError(response, 400, "bad_request", "the roster's version is not the current plus one");
  }
}

function rosterRoute(state: OwnerState, call: Call, response: ServerResponse): void {
  if (call.method === "PUT") {
    putRoster(state, call, response);
  } else if (state.roster === null) {
    sendError(response, 404, "not_found", "the cache has no roster yet");
  } else {
    response.writeHead(200, {
      "content-type": BINARY_TYPE,
      etag: `"v${String(rosterVersionOf(state.roster) ?? 0)}"`,
    });
    response.end(state.roster);
  }
}

function putVault(state: OwnerState, call: Call, response: ServerResponse): void {
  const body: unknown = JSON.parse(call.body);
  const version =
    typeof body === "object" && body !== null && "version" in body ? body.version : null;
  const text = typeof body === "object" && body !== null && "vault" in body ? body.vault : null;
  const bytes = typeof text === "string" ? Buffer.from(text, "base64") : Buffer.alloc(0);
  const expected = (state.vault?.version ?? 0) + 1;
  if (
    bytes.length === 0 ||
    bytes.length > VAULT_BYTES_MAX ||
    !bytes.toString("latin1").startsWith(AGE_HEADER)
  ) {
    sendError(response, 400, "bad_request", "the vault is not a sealed age file");
  } else if (version === expected) {
    state.vault = { version: expected, bytes };
    sendJson(response, 200, { version: expected, updated_at: Math.floor(Date.now() / 1000) });
  } else {
    sendJson(response, 409, {
      error: {
        code: "conflict",
        reason: "vault_version",
        message: `the stored vault is at version ${String(expected - 1)}`,
        retryable: false,
        request_id: "01jc4z5a9r0d6e7f8g9h0k1m2n",
      },
    });
  }
}

function vaultRoute(state: OwnerState, call: Call, response: ServerResponse): void {
  response.setHeader("cache-control", "no-store");
  if (call.method === "PUT") {
    putVault(state, call, response);
  } else if (state.vault === null) {
    sendError(response, 404, "not_found", "no vault");
  } else if (call.method === "DELETE") {
    state.vault = null;
    response.writeHead(204).end();
  } else {
    sendJson(response, 200, {
      version: state.vault.version,
      vault: state.vault.bytes.toString("base64"),
      updated_at: 1_790_000_000,
    });
  }
}

/** `GET, PUT …/roster` and `GET, PUT, DELETE …/vault`, for a caller who holds `cache:admin`. */
export function handleOwnerRoute(state: OwnerState, call: Call, response: ServerResponse): void {
  if (!state.cacheAdmin) {
    sendError(response, 403, "forbidden", "cache admin required");
  } else if (call.pathname.endsWith("/roster")) {
    rosterRoute(state, call, response);
  } else {
    vaultRoute(state, call, response);
  }
}
