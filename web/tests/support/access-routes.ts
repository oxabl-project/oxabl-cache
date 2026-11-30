import type { ServerResponse } from "node:http";
import { CACHE_DOCS, CACHE_MAIN, TENANT } from "./data.ts";
import { type Call, readBodyJson, sendError, sendJson } from "./http.ts";

const POLICIES_MAX = 64;

export interface StoredPolicy {
  readonly name: string;
  readonly issuer: string;
  readonly claim: string;
  /** What the server holds only as a keyed hash. No response ever carries it. */
  readonly value: string;
  readonly grants: readonly { cache: string; scopes: readonly string[] }[];
  readonly createdAt: number;
}

export interface FakeJoinRequest {
  readonly id: string;
  readonly label: string;
  readonly descriptor: string;
  readonly idToken: string;
  readonly createdAt: number;
}

/** The part of the fake server's state that the sign-in and join routes read and change. */
export interface AccessState {
  loginConfig: { issuer: string; clientId: string } | null;
  readonly issuers: string[];
  readonly accessPolicies: StoredPolicy[];
  readonly joinRequests: FakeJoinRequest[];
  /** `false` answers 501 `not_configured` on policy creation. */
  policiesConfigured: boolean;
  /** Join requests answer 403 unless the caller holds `cache:admin`. */
  cacheAdmin: boolean;
  /** What an owner decided for a join request, by id; a decided request is no longer pending. */
  readonly decisions: Map<string, string>;
}

const KNOWN_CACHES = new Set([CACHE_MAIN, CACHE_DOCS]);
const HUMAN_SCOPES = new Set(["read", "write:personal"]);

export function isAccessRoute(pathname: string): boolean {
  return pathname === "/v1/tenant/sign-in" || pathname === "/v1/tenant/access-policies";
}

export function isJoinStateRoute(pathname: string): boolean {
  return /^\/v1\/caches\/[^/]+\/join-requests\/[^/]+\/state$/u.test(pathname);
}

export function isJoinRoute(pathname: string): boolean {
  return /^\/v1\/caches\/[^/]+\/join-requests$/u.test(pathname);
}

function readString(source: Record<string, unknown>, key: string): string {
  const value = source[key];
  return typeof value === "string" ? value : "";
}

function problemWith(body: Record<string, unknown>, state: AccessState): string | null {
  const name = readString(body, "name");
  const claim = readString(body, "claim");
  const value = readString(body, "value");
  if (name === "" || Buffer.byteLength(name) > 128 || /\p{Cc}/u.test(name)) {
    return "a policy name is 1 to 128 printable characters";
  }
  if (!/^[!-~]{1,128}$/u.test(claim)) {
    return "a claim name is 1 to 128 printable ASCII characters";
  }
  if (value === "" || Buffer.byteLength(value) > 512) {
    return "a claim value is 1 to 512 bytes";
  }
  if (!state.issuers.includes(readString(body, "issuer"))) {
    return "the issuer is not registered for this tenant";
  }
  return null;
}

function asRecord(value: unknown): Record<string, unknown> {
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    return Object.fromEntries(Object.entries(value));
  }
  return {};
}

function stringsOf(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === "string")
    : [];
}

function parseGrants(body: Record<string, unknown>): StoredPolicy["grants"] | string {
  const raw = body["grants"];
  if (!Array.isArray(raw) || raw.length === 0) {
    return "a policy grants at least one cache";
  }
  const grants: { cache: string; scopes: readonly string[] }[] = [];
  for (const item of raw) {
    const entry = asRecord(item);
    const cache = readString(entry, "cache");
    const scopes = stringsOf(entry["scopes"]);
    if (!KNOWN_CACHES.has(cache)) {
      return "an access grant names a cache of this tenant";
    }
    if (scopes.length === 0 || !scopes.every((scope) => HUMAN_SCOPES.has(scope))) {
      return "an access policy grants read and write:personal only";
    }
    grants.push({ cache, scopes });
  }
  return grants;
}

function fingerprint(policy: StoredPolicy): string {
  const { name, issuer, claim, value, grants } = policy;
  return JSON.stringify({ name, issuer, claim, value, grants });
}

function createPolicy(
  state: AccessState,
  body: Record<string, unknown>,
  response: ServerResponse,
): void {
  if (!state.policiesConfigured) {
    sendError(response, 501, "not_configured", "the claim hash key is not configured");
    return;
  }
  const problem = problemWith(body, state);
  const grants = parseGrants(body);
  if (problem !== null || typeof grants === "string") {
    sendError(response, 400, "bad_request", problem ?? (typeof grants === "string" ? grants : ""));
    return;
  }
  const policy: StoredPolicy = {
    name: readString(body, "name"),
    issuer: readString(body, "issuer"),
    claim: readString(body, "claim"),
    value: readString(body, "value"),
    grants,
    createdAt: Math.floor(Date.now() / 1000),
  };
  const existing = state.accessPolicies.find((candidate) => candidate.name === policy.name);
  if (existing !== undefined) {
    if (fingerprint(existing) === fingerprint(policy)) {
      sendJson(response, 200, { name: policy.name });
    } else {
      sendError(response, 409, "conflict", "a policy of this name exists with other content");
    }
    return;
  }
  if (state.accessPolicies.length >= POLICIES_MAX) {
    sendError(response, 400, "bad_request", "a tenant holds at most 64 access policies");
    return;
  }
  state.accessPolicies.push(policy);
  sendJson(response, 201, { name: policy.name });
}

function listPolicies(state: AccessState): unknown {
  return {
    policies: state.accessPolicies.map((policy) => ({
      name: policy.name,
      issuer: policy.issuer,
      claim: policy.claim,
      grants: policy.grants,
      created_at: policy.createdAt,
    })),
  };
}

function signInRoute(
  state: AccessState,
  method: string,
  body: string,
  response: ServerResponse,
): void {
  if (method === "GET") {
    if (state.loginConfig === null) {
      sendError(response, 404, "not_found", "no sign-in issuer is set");
    } else {
      sendJson(response, 200, {
        issuer: state.loginConfig.issuer,
        client_id: state.loginConfig.clientId,
      });
    }
  } else if (method === "PUT") {
    const issuer = readString(readBodyJson(body), "issuer");
    if (state.issuers.includes(issuer)) {
      state.loginConfig = { issuer, clientId: `oxabl-cache:${TENANT}` };
      response.writeHead(204).end();
    } else {
      sendError(response, 400, "bad_request", "the issuer is not registered for this tenant");
    }
  } else if (method === "DELETE") {
    state.loginConfig = null;
    response.writeHead(204).end();
  } else {
    sendError(response, 404, "not_found", "not found");
  }
}

/** The tenant routes for the sign-in issuer and access policies; the caller is a tenant admin. */
export function handleAccessRoute(
  state: AccessState,
  request: { method: string; pathname: string; body: string },
  response: ServerResponse,
): void {
  if (request.pathname === "/v1/tenant/sign-in") {
    signInRoute(state, request.method, request.body, response);
  } else if (request.method === "GET") {
    sendJson(response, 200, listPolicies(state));
  } else if (request.method === "POST") {
    createPolicy(state, readBodyJson(request.body), response);
  } else if (request.method === "DELETE") {
    const name = readString(readBodyJson(request.body), "name");
    const at = state.accessPolicies.findIndex((policy) => policy.name === name);
    if (at < 0) {
      sendError(response, 404, "not_found", "no such policy");
    } else {
      state.accessPolicies.splice(at, 1);
      response.writeHead(204).end();
    }
  } else {
    sendError(response, 404, "not_found", "not found");
  }
}

/** `GET /v1/caches/{cache}/join-requests`: pending requests, with the raw ID token as the server sends it. */
export function handleJoinRoute(state: AccessState, response: ServerResponse): void {
  if (!state.cacheAdmin) {
    sendError(response, 403, "forbidden", "cache admin required");
    return;
  }
  sendJson(response, 200, {
    requests: state.joinRequests
      .filter((request) => !state.decisions.has(request.id))
      .map((request) => ({
        id: request.id,
        principal: "p_user_2",
        label: request.label,
        descriptor: request.descriptor,
        id_token: request.idToken,
        created_at: request.createdAt,
        state: "pending",
        decided_at: null,
      })),
  });
}

/** `POST …/join-requests/{id}/state`: 204, 404 for an unknown request, 409 when decided. */
export function handleJoinStateRoute(
  state: AccessState,
  call: Call,
  response: ServerResponse,
): void {
  const id = decodeURIComponent(call.pathname.split("/")[5] ?? "");
  const decided = readString(readBodyJson(call.body), "state");
  if (!state.cacheAdmin) {
    sendError(response, 403, "forbidden", "cache admin required");
  } else if (call.method !== "POST" || (decided !== "approved" && decided !== "rejected")) {
    sendError(response, 400, "bad_request", "the state is approved or rejected");
  } else if (!state.joinRequests.some((request) => request.id === id)) {
    sendError(response, 404, "not_found", "no such join request");
  } else if (state.decisions.has(id)) {
    sendError(response, 409, "conflict", "the request is already decided");
  } else {
    state.decisions.set(id, decided);
    response.writeHead(204).end();
  }
}
