import { createHash, randomBytes } from "node:crypto";
import type { ServerResponse } from "node:http";
import { type Listening, listen, readBody } from "./http.ts";

/** What a test can make the identity provider do wrong. */
export interface IdpBehaviour {
  state: "echo" | "wrong";
  nonce: "echo" | "wrong";
}

interface AuthorizationCode {
  readonly challenge: string;
  readonly nonce: string;
  readonly redirectUri: string;
  used: boolean;
}

export interface FakeIdp {
  readonly issuer: string;
  readonly behaviour: IdpBehaviour;
  readonly allowRedirect: (uri: string) => void;
  /** Query strings of every authorization request, as the browser sent them. */
  readonly authorizations: URLSearchParams[];
  /** Every callback address the provider sent a browser back to. */
  readonly callbacks: string[];
  /** Every ID token issued, with its audience. */
  readonly issued: Map<string, string>;
  readonly close: () => Promise<void>;
}

interface Context {
  issuer: string;
  readonly clientId: string;
  readonly behaviour: IdpBehaviour;
  readonly redirects: Set<string>;
  readonly codes: Map<string, AuthorizationCode>;
  readonly authorizations: URLSearchParams[];
  readonly callbacks: string[];
  readonly issued: Map<string, string>;
}

function base64Url(bytes: Buffer): string {
  return bytes.toString("base64url");
}

function idToken(claims: Record<string, unknown>): string {
  const header = base64Url(Buffer.from(JSON.stringify({ alg: "RS256", typ: "JWT" })));
  const payload = base64Url(Buffer.from(JSON.stringify(claims)));
  return `${header}.${payload}.${base64Url(randomBytes(32))}`;
}

function authorizationProblems(context: Context, query: URLSearchParams): string[] {
  const checks: readonly (readonly [boolean, string])[] = [
    [query.get("response_type") === "code", "response_type must be code"],
    [query.get("client_id") === context.clientId, "unknown client_id"],
    [context.redirects.has(query.get("redirect_uri") ?? ""), "redirect_uri is not registered"],
    [(query.get("scope") ?? "").split(" ").includes("openid"), "scope lacks openid"],
    [query.get("code_challenge_method") === "S256", "code_challenge_method must be S256"],
    [(query.get("code_challenge") ?? "") !== "", "code_challenge missing"],
    [(query.get("state") ?? "") !== "", "state missing"],
    [(query.get("nonce") ?? "") !== "", "nonce missing"],
  ];
  return checks.filter(([holds]) => !holds).map(([, problem]) => problem);
}

function authorize(context: Context, url: URL, response: ServerResponse): void {
  const query = url.searchParams;
  context.authorizations.push(query);
  const problems = authorizationProblems(context, query);
  if (problems.length > 0) {
    response.writeHead(400, { "content-type": "text/plain" });
    response.end(`invalid authorization request: ${problems.join("; ")}`);
    return;
  }
  const redirectUri = query.get("redirect_uri") ?? "";
  const code = base64Url(randomBytes(16));
  context.codes.set(code, {
    challenge: query.get("code_challenge") ?? "",
    nonce: query.get("nonce") ?? "",
    redirectUri,
    used: false,
  });
  const back = new URL(redirectUri);
  back.searchParams.set("code", code);
  const echoed = query.get("state") ?? "";
  back.searchParams.set("state", context.behaviour.state === "wrong" ? "forged-state" : echoed);
  context.callbacks.push(back.toString());
  response.writeHead(302, { location: back.toString() }).end();
}

function tokenProblem(
  context: Context,
  form: URLSearchParams,
  grant: AuthorizationCode | undefined,
): string {
  const challenge = base64Url(
    createHash("sha256")
      .update(form.get("code_verifier") ?? "")
      .digest(),
  );
  if (form.get("grant_type") !== "authorization_code") {
    return "unsupported_grant_type";
  }
  if (grant === undefined || grant.used) {
    return "invalid_grant";
  }
  if (grant.challenge !== challenge) {
    return "invalid_grant: the PKCE verifier does not match the challenge";
  }
  if (grant.redirectUri !== form.get("redirect_uri")) {
    return "invalid_grant: redirect_uri differs";
  }
  return form.get("client_id") === context.clientId ? "" : "invalid_client";
}

function token(context: Context, body: string, response: ServerResponse): void {
  const form = new URLSearchParams(body);
  const grant = context.codes.get(form.get("code") ?? "");
  const problem = tokenProblem(context, form, grant);
  if (problem !== "" || grant === undefined) {
    response.writeHead(400, { "content-type": "application/json" });
    response.end(JSON.stringify({ error: problem }));
    return;
  }
  grant.used = true;
  const now = Math.floor(Date.now() / 1000);
  const jwt = idToken({
    iss: context.issuer,
    sub: "user-1",
    aud: context.clientId,
    iat: now,
    exp: now + 300,
    nonce: context.behaviour.nonce === "wrong" ? "forged-nonce" : grant.nonce,
    preferred_username: "ada",
  });
  context.issued.set(jwt, context.clientId);
  response.writeHead(200, { "content-type": "application/json" });
  response.end(JSON.stringify({ id_token: jwt, access_token: "unused", token_type: "Bearer" }));
}

/** An OIDC provider with discovery, an authorize redirect and a PKCE-checking token endpoint. */
export async function startFakeIdp(clientId: string): Promise<FakeIdp> {
  const context: Context = {
    issuer: "",
    clientId,
    behaviour: { state: "echo", nonce: "echo" },
    redirects: new Set(),
    codes: new Map(),
    authorizations: [],
    callbacks: [],
    issued: new Map(),
  };
  const listening: Listening = await listen(async (request, response) => {
    const url = new URL(request.url ?? "/", context.issuer);
    response.setHeader("access-control-allow-origin", "*");
    if (url.pathname === "/.well-known/openid-configuration") {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(
        JSON.stringify({
          issuer: context.issuer,
          authorization_endpoint: `${context.issuer}/authorize`,
          token_endpoint: `${context.issuer}/token`,
          jwks_uri: `${context.issuer}/jwks`,
        }),
      );
    } else if (url.pathname === "/authorize") {
      authorize(context, url, response);
    } else if (url.pathname === "/token" && request.method === "POST") {
      token(context, await readBody(request), response);
    } else {
      response.writeHead(404).end();
    }
  });
  context.issuer = listening.origin;
  return {
    issuer: listening.origin,
    behaviour: context.behaviour,
    allowRedirect: (uri) => {
      context.redirects.add(uri);
    },
    authorizations: context.authorizations,
    callbacks: context.callbacks,
    issued: context.issued,
    close: listening.close,
  };
}
