import { type Api, type ApiFailure, createApi } from "./api.ts";
import {
  authorizationUrl,
  challengeOf,
  discover,
  exchangeCode,
  newNonce,
  newState,
  newVerifier,
  nonceClaim,
  type SignInError,
} from "./oidc.ts";
import { decodeExchange, decodeLoginConfig, type LoginConfig } from "./protocol.ts";
import { err, ok, type Result } from "./result.ts";
import {
  rememberTenant,
  savePendingSignIn,
  saveSession,
  takePendingSignIn,
  type Session,
} from "./session.ts";

/** What sign-in needs from the page: where it runs, where state is kept and what time it is. */
export interface SignInEnv {
  readonly origin: string;
  readonly callbackPath: string;
  readonly storage: Storage;
  readonly nowSeconds: () => number;
}

function fail(message: string): Result<never, SignInError> {
  return err({ message });
}

/**
 * Asks the server how to sign in. The tenant comes from the dashboard's address; a
 * single-tenant server needs none, so `null` sends none.
 */
export async function fetchLoginConfig(
  origin: string,
  tenant: string | null,
): Promise<Result<LoginConfig, ApiFailure>> {
  const query = tenant === null ? "" : `?tenant=${encodeURIComponent(tenant)}`;
  const api = createApi({ origin, token: null });
  return api.get(`/v1/auth/login-config${query}`, decodeLoginConfig);
}

/**
 * Saves the PKCE verifier, state and nonce for the callback and returns the address to go to. */
export async function beginSignIn(
  config: LoginConfig,
  tenantRequested: string | null,
  env: SignInEnv,
): Promise<Result<string, SignInError>> {
  const discovery = await discover(config.issuer);
  if (!discovery.ok) {
    return discovery;
  }
  const verifier = newVerifier();
  const state = newState();
  const nonce = newNonce();
  const redirectUri = new URL(env.callbackPath, env.origin).toString();
  savePendingSignIn(env.storage, {
    state,
    nonce,
    verifier,
    tenant: config.tenant,
    tenantRequested,
    issuer: config.issuer,
    clientId: config.clientId,
    redirectUri,
    tokenEndpoint: discovery.value.tokenEndpoint,
    startedAtSeconds: env.nowSeconds(),
  });
  return ok(
    authorizationUrl({
      authorizationEndpoint: discovery.value.authorizationEndpoint,
      clientId: config.clientId,
      redirectUri,
      scopes: config.scopes,
      state,
      nonce,
      challenge: await challengeOf(verifier),
    }),
  );
}

/** Completes the sign-in from the callback address, and stores the session on success. */
export async function finishSignIn(
  query: URLSearchParams,
  env: SignInEnv,
  api: Api,
): Promise<Result<Session, SignInError>> {
  const providerError = query.get("error");
  if (providerError !== null) {
    return fail(`The identity provider refused the sign-in (${providerError}).`);
  }
  const pending = takePendingSignIn(env.storage, env.nowSeconds());
  if (pending === null) {
    return fail("No sign-in is in progress in this tab, or it took too long. Start again.");
  }
  if (query.get("state") !== pending.state) {
    return fail("The sign-in answer does not match this tab's request (state). It was refused.");
  }
  const code = query.get("code");
  if (code === null || code === "") {
    return fail("The identity provider sent no authorization code.");
  }
  const idToken = await exchangeCode({
    tokenEndpoint: pending.tokenEndpoint,
    clientId: pending.clientId,
    redirectUri: pending.redirectUri,
    code,
    verifier: pending.verifier,
  });
  if (!idToken.ok) {
    return idToken;
  }
  if (nonceClaim(idToken.value) !== pending.nonce) {
    return fail("The ID token does not match this tab's request (nonce). It was refused.");
  }
  const body =
    pending.tenantRequested === null
      ? { id_token: idToken.value }
      : { tenant: pending.tenantRequested, id_token: idToken.value };
  const exchange = await api.post("/v1/auth/oidc", body, decodeExchange);
  if (!exchange.ok) {
    return fail("The cache server did not accept the sign-in.");
  }
  if (exchange.value.expiresAtSeconds <= env.nowSeconds()) {
    return fail("The cache server issued a session that has already expired.");
  }
  const session: Session = {
    token: exchange.value.token,
    expiresAtSeconds: exchange.value.expiresAtSeconds,
    tenant: pending.tenant,
    grants: exchange.value.grants,
  };
  saveSession(env.storage, session);
  rememberTenant(env.storage, pending.tenantRequested);
  return ok(session);
}
