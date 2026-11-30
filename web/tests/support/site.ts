import { readFile } from "node:fs/promises";
import path from "node:path";
import { createFakeApi, type FakeApi } from "./fake-api.ts";
import { type FakeIdp, startFakeIdp } from "./fake-idp.ts";
import { createJoinIdp, JOIN_ISSUER, type JoinIdp } from "./join-idp.ts";
import { listen } from "./http.ts";
import { TENANT } from "./data.ts";

const DIST = path.resolve(import.meta.dirname, "../../dist");
const BASE = "/app/";

const TYPES: Readonly<Record<string, string>> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".json": "application/json",
  ".wasm": "application/wasm",
  ".woff2": "font/woff2",
  ".png": "image/png",
  ".ico": "image/x-icon",
  ".webmanifest": "application/json",
  ".txt": "text/plain; charset=utf-8",
};

/**
 * The policy the server sets on `/app/`, in the server's order (`tests/policy.spec.ts` compares the
 * two), with the issuers' origins allowed to connect.
 */
export function contentSecurityPolicy(issuerOrigins: readonly string[]): string {
  return [
    "default-src 'none'",
    "script-src 'self' 'wasm-unsafe-eval'",
    "style-src 'self'",
    "img-src 'self' data:",
    "font-src 'self'",
    `connect-src 'self' ${issuerOrigins.join(" ")}`,
    "worker-src 'self'",
    "frame-ancestors 'none'",
    "base-uri 'none'",
    "form-action 'none'",
    "require-trusted-types-for 'script'",
  ].join("; ");
}

export interface World {
  readonly origin: string;
  readonly idp: FakeIdp;
  /** The issuer a test owner's vault pins; the page reaches it through a routed address. */
  readonly joinIdp: JoinIdp;
  readonly api: FakeApi;
  readonly close: () => Promise<void>;
}

function filePath(pathname: string): string | null {
  const relative = pathname.slice(BASE.length);
  const target = relative === "" || relative.endsWith("/") ? `${relative}index.html` : relative;
  const resolved = path.resolve(DIST, target);
  return resolved.startsWith(`${DIST}${path.sep}`) ? resolved : null;
}

/** Serves `dist/` under `/app/` with the production headers, and the fake API under `/v1/`. */
export async function startWorld(): Promise<World> {
  const idp = await startFakeIdp(`oxabl-cache:${TENANT}`);
  const api = createFakeApi((idToken, audience) => idp.issued.get(idToken) === audience);
  api.state.issuers.push(idp.issuer);
  api.state.loginConfig = { issuer: idp.issuer, clientId: `oxabl-cache:${TENANT}` };
  const joinIdp = createJoinIdp();
  const csp = contentSecurityPolicy([idp.issuer, JOIN_ISSUER]);
  const site = await listen(async (request, response) => {
    const url = new URL(request.url ?? "/", "http://site.invalid");
    if (url.pathname.startsWith("/v1/")) {
      await api.handle(request, response);
      return;
    }
    const file = url.pathname.startsWith(BASE) ? filePath(url.pathname) : null;
    const body = file === null ? null : await readFile(file).catch(() => null);
    if (file === null || body === null) {
      response.writeHead(404, { "content-type": "text/plain" }).end("not found");
      return;
    }
    response.writeHead(200, {
      "content-type": TYPES[path.extname(file)] ?? "application/octet-stream",
      "content-security-policy": csp,
      "cross-origin-opener-policy": "same-origin",
      "referrer-policy": "no-referrer",
      "cache-control": "no-store",
    });
    response.end(body);
  });
  idp.allowRedirect(`${site.origin}${BASE}callback/`);
  return {
    origin: site.origin,
    idp,
    joinIdp,
    api,
    close: async () => {
      await site.close();
      await idp.close();
    },
  };
}
