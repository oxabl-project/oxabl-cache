import { randomBytes } from "node:crypto";
import type { IncomingHttpHeaders, IncomingMessage, ServerResponse } from "node:http";
import { CACHE_DOCS, CACHE_MAIN, PRINCIPAL, TENANT } from "./data.ts";
import {
  type AccessState,
  handleAccessRoute,
  handleJoinRoute,
  handleJoinStateRoute,
  isAccessRoute,
  isJoinRoute,
  isJoinStateRoute,
} from "./access-routes.ts";
import { type Call, readBodyBytes, sendError, sendJson } from "./http.ts";
import { handleOwnerRoute, isOwnerRoute, type OwnerState } from "./owner-routes.ts";
import { LIVE_BYTES, quota, tenantData } from "./tenant-data.ts";

export interface RecordedRequest {
  readonly method: string;
  readonly url: string;
  readonly authorization: string | null;
  readonly body: string;
  /** Every header the page sent, lower-cased. */
  readonly headers: IncomingHttpHeaders;
  /** The body's exact bytes; the roster is binary. */
  readonly rawBody: Buffer;
}

/** What a test can change about the fake cache server while the page is open. */
export interface ApiState extends AccessState, OwnerState {
  tenantAdmin: boolean;
  sessionSeconds: number;
  /** Status to answer on one tenant route instead of its data, keyed by path. */
  readonly failing: Map<string, number>;
  rosterVersion: number;
  /** What every cache has stored and has in flight, in bytes, against a hard quota of 20 GiB. */
  liveBytes: number;
  pendingBytes: number;
  /** A single-tenant server needs no tenant on sign-in; a multi-tenant one refuses without. */
  singleTenant: boolean;
}

export interface FakeApi {
  readonly state: ApiState;
  readonly requests: RecordedRequest[];
  /** Makes every session token answer 401 from now on. */
  readonly revokeSessions: () => void;
  readonly handle: (request: IncomingMessage, response: ServerResponse) => Promise<void>;
}

type IdTokenCheck = (idToken: string, audience: string) => boolean;

interface Context {
  readonly state: ApiState;
  readonly requests: RecordedRequest[];
  readonly sessions: Map<string, number>;
  readonly verifyIdToken: IdTokenCheck;
}

const SCOPES_MEMBER = ["read", "write:personal"];
const BEARER = "Bearer ";

function nowSeconds(): number {
  return Math.floor(Date.now() / 1000);
}

function bearerOf(request: IncomingMessage): string {
  const header = request.headers.authorization ?? "";
  return header.startsWith(BEARER) ? header.slice(BEARER.length) : "";
}

function cacheEntry(id: string, name: string, state: ApiState): Record<string, unknown> {
  const owner = state.cacheAdmin && id === CACHE_MAIN;
  return {
    id,
    display_name: name,
    scopes: owner ? [...SCOPES_MEMBER, "cache:admin"] : SCOPES_MEMBER,
    epoch: 3,
    roster_version: state.rosterVersion,
    quota: quota(state.liveBytes, state.pendingBytes),
  };
}

function exchangeRequest(body: string): { tenant: string | null; idToken: string } | null {
  const parsed: unknown = JSON.parse(body);
  if (typeof parsed !== "object" || parsed === null) {
    return null;
  }
  const tenant = "tenant" in parsed ? parsed.tenant : null;
  const idToken = "id_token" in parsed ? parsed.id_token : null;
  if (typeof idToken !== "string" || (tenant !== null && typeof tenant !== "string")) {
    return null;
  }
  return { tenant, idToken };
}

function exchange(context: Context, body: string, response: ServerResponse): void {
  const asked = exchangeRequest(body);
  const tenant = asked?.tenant ?? (context.state.singleTenant ? TENANT : null);
  if (asked === null || tenant !== TENANT) {
    sendError(response, 400, "bad_request", "the tenant is missing or unknown");
    return;
  }
  if (!context.verifyIdToken(asked.idToken, `oxabl-cache:${tenant}`)) {
    sendError(response, 401, "unauthenticated", "credential rejected");
    return;
  }
  const token = `oxs_${randomBytes(20).toString("hex")}`;
  const expiresAt = nowSeconds() + context.state.sessionSeconds;
  context.sessions.set(token, expiresAt);
  sendJson(response, 200, {
    token,
    expires_at: expiresAt,
    grants: [{ cache: CACHE_MAIN, scopes: SCOPES_MEMBER }],
  });
}

function loginConfig(context: Context, url: URL, response: ServerResponse): void {
  const asked = url.searchParams.get("tenant");
  const { loginConfig: config } = context.state;
  if (asked === null && !context.state.singleTenant) {
    sendError(response, 400, "bad_request", "this server hosts several tenants: name one");
    return;
  }
  if (config === null || (asked !== null && asked !== TENANT)) {
    sendError(response, 404, "not_found", "sign-in is not set up");
    return;
  }
  sendJson(response, 200, {
    tenant: TENANT,
    issuer: config.issuer,
    client_id: config.clientId,
    scopes: ["openid", "profile", "email"],
  });
}

function tenantRoute(context: Context, call: Call, response: ServerResponse): void {
  const { state } = context;
  const { pathname } = call;
  const forced = state.failing.get(pathname);
  const data = tenantData(pathname, state, nowSeconds());
  if (!state.tenantAdmin) {
    sendError(response, 403, "forbidden", "tenant admin required");
  } else if (isAccessRoute(pathname)) {
    handleAccessRoute(state, call, response);
  } else if (forced === undefined && data === undefined) {
    sendError(response, 404, "not_found", "not found");
  } else if (forced === undefined) {
    sendJson(response, 200, data);
  } else {
    sendError(response, forced, "internal", "the fake server was told to fail");
  }
}

function cacheInfo(state: ApiState): Record<string, unknown> {
  return {
    id: CACHE_MAIN,
    display_name: "Monorepo main",
    epoch: 3,
    roster_version: state.rosterVersion,
    dictionary_version: 2,
    store: { kind: "s3", if_none_match: true, checksum_sha256: false },
    limits: { lookup_ids: 10_000, commit_entries: 2_000, pack_bytes: 33_554_432 },
    quota: quota(state.liveBytes, state.pendingBytes),
  };
}

function route(context: Context, call: Call, response: ServerResponse): void {
  const { state } = context;
  const url = { pathname: call.pathname };
  if (url.pathname === "/v1/me") {
    sendJson(response, 200, {
      tenant: TENANT,
      principal: PRINCIPAL,
      tenant_admin: state.tenantAdmin,
      caches: [
        cacheEntry(CACHE_DOCS, "Docs site", state),
        cacheEntry(CACHE_MAIN, "Monorepo main", state),
      ],
    });
  } else if (url.pathname === `/v1/caches/${CACHE_MAIN}`) {
    sendJson(response, 200, cacheInfo(state));
  } else if (isOwnerRoute(url.pathname)) {
    handleOwnerRoute(state, call, response);
  } else if (isJoinStateRoute(url.pathname)) {
    handleJoinStateRoute(state, call, response);
  } else if (isJoinRoute(url.pathname)) {
    const forced = state.failing.get(url.pathname);
    if (forced === undefined) {
      handleJoinRoute(state, response);
    } else {
      sendError(response, forced, "internal", "the fake server was told to fail");
    }
  } else if (url.pathname.startsWith("/v1/tenant/")) {
    tenantRoute(context, call, response);
  } else {
    sendError(response, 404, "not_found", "not found");
  }
}

async function handle(
  context: Context,
  request: IncomingMessage,
  response: ServerResponse,
): Promise<void> {
  const url = new URL(request.url ?? "/", "http://fake.invalid");
  const rawBody = await readBodyBytes(request);
  const body = rawBody.toString("utf8");
  context.requests.push({
    method: request.method ?? "GET",
    url: `${url.pathname}${url.search}`,
    authorization: request.headers.authorization ?? null,
    body,
    headers: request.headers,
    rawBody,
  });
  const expiresAt = context.sessions.get(bearerOf(request));
  if (url.pathname === "/v1/auth/login-config") {
    loginConfig(context, url, response);
  } else if (url.pathname === "/v1/auth/oidc" && request.method === "POST") {
    exchange(context, body, response);
  } else if (expiresAt === undefined || expiresAt <= nowSeconds()) {
    sendError(response, 401, "unauthenticated", "missing, expired or revoked credential");
  } else if (url.pathname === "/v1/auth/session" && request.method === "DELETE") {
    context.sessions.delete(bearerOf(request));
    response.writeHead(204).end();
  } else {
    const call = {
      method: request.method ?? "GET",
      pathname: url.pathname,
      body,
      rawBody,
      headers: request.headers,
    };
    route(context, call, response);
  }
}

/** The slice of the cache server the dashboard calls, with real status codes and envelopes. */
export function createFakeApi(verifyIdToken: IdTokenCheck): FakeApi {
  const context: Context = {
    state: {
      tenantAdmin: true,
      loginConfig: null,
      issuers: ["https://token.actions.example.test"],
      accessPolicies: [],
      joinRequests: [],
      policiesConfigured: true,
      cacheAdmin: false,
      sessionSeconds: 3_600,
      failing: new Map(),
      rosterVersion: 12,
      singleTenant: false,
      liveBytes: LIVE_BYTES,
      pendingBytes: 0,
      decisions: new Map(),
      roster: null,
      vault: null,
      rosterConflicts: 0,
      staleStatus: 412,
    },
    requests: [],
    sessions: new Map(),
    verifyIdToken,
  };
  return {
    state: context.state,
    requests: context.requests,
    revokeSessions: () => {
      context.sessions.clear();
    },
    handle: async (request, response) => {
      await handle(context, request, response);
    },
  };
}
