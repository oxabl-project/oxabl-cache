import { createPublicKey, generateKeyPairSync, type KeyObject, sign } from "node:crypto";
import type { Page } from "@playwright/test";
import { TENANT } from "./data.ts";

/** The issuer a test owner's vault pins. The page reaches it through a routed address. */
export const JOIN_ISSUER = "https://join-idp.example.test";
const KEY_ID = "join-key-1";

export interface IdpRequest {
  readonly method: string;
  readonly url: string;
  readonly headers: Record<string, string>;
  readonly body: string;
}

export interface TokenClaims {
  readonly nonce: string;
  readonly iss?: string;
  readonly aud?: string;
  readonly sub?: string;
}

/** An OIDC provider that signs real ES256 ID tokens and serves its public key with CORS. */
export interface JoinIdp {
  readonly requests: IdpRequest[];
  /** What a test can make the discovery document say wrong. `null` keeps the right value. */
  readonly behaviour: { discoveryIssuer: string | null; jwksUri: string | null };
  /** A signed ID token for a join request; `key` signs with another key than the served one. */
  readonly token: (claims: TokenClaims, key?: KeyObject) => string;
  /** A private key whose public half this provider does not serve. */
  readonly strangerKey: () => KeyObject;
  readonly install: (page: Page) => Promise<void>;
}

function encode(value: unknown): string {
  return Buffer.from(JSON.stringify(value)).toString("base64url");
}

function signedToken(claims: TokenClaims, key: KeyObject): string {
  const now = Math.floor(Date.now() / 1000);
  const header = encode({ alg: "ES256", typ: "JWT", kid: KEY_ID });
  const payload = encode({
    iss: claims.iss ?? JOIN_ISSUER,
    sub: claims.sub ?? "person-1",
    aud: claims.aud ?? `oxabl-cache:${TENANT}`,
    iat: now - 60,
    exp: now + 600,
    nonce: claims.nonce,
  });
  const signature = sign("sha256", Buffer.from(`${header}.${payload}`), {
    key,
    dsaEncoding: "ieee-p1363",
  });
  return `${header}.${payload}.${signature.toString("base64url")}`;
}

export function createJoinIdp(): JoinIdp {
  const { privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  const jwk = Object.assign(createPublicKey(privateKey).export({ format: "jwk" }), {
    kid: KEY_ID,
    alg: "ES256",
    use: "sig",
  });
  const requests: IdpRequest[] = [];
  const behaviour: JoinIdp["behaviour"] = { discoveryIssuer: null, jwksUri: null };
  const documentAt = (pathname: string): unknown => {
    if (pathname === "/keys") {
      return { keys: [jwk] };
    }
    return pathname === "/.well-known/openid-configuration"
      ? {
          issuer: behaviour.discoveryIssuer ?? JOIN_ISSUER,
          jwks_uri: behaviour.jwksUri ?? `${JOIN_ISSUER}/keys`,
        }
      : undefined;
  };
  return {
    requests,
    behaviour,
    token: (claims, key = privateKey) => signedToken(claims, key),
    strangerKey: () => generateKeyPairSync("ec", { namedCurve: "P-256" }).privateKey,
    install: async (page) => {
      await page.route(`${JOIN_ISSUER}/**`, async (route) => {
        const request = route.request();
        requests.push({
          method: request.method(),
          url: request.url(),
          headers: request.headers(),
          body: request.postData() ?? "",
        });
        const document = documentAt(new URL(request.url()).pathname);
        await route.fulfill({
          status: document === undefined ? 404 : 200,
          headers: { "access-control-allow-origin": "*", "content-type": "application/json" },
          body: JSON.stringify(document ?? {}),
        });
      });
    },
  };
}
