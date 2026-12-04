import { postToApp } from './app';
import { stringField, stringsField } from './decode';
import { authorizationUrl, challengeOf, type Discovery, discover, exchangeCode, newVerifier } from './oidc';
import { type FinishPath, nowSeconds, savePendingSignIn, takePendingSignIn } from './pending';
import { fail, ok, type Result, type SignInError } from './result';

export const CALLBACK_PATH = '/sign-in/callback';
export const PROOF_TOKEN_PATH = '/settings/sign-in/proof/token';
export const WIZARD_TOKEN_PATH = '/identity-provider/token';

/**
 * The paths below are a place's: `base` is empty in a self-hosted install and `/orgs/{id}` in an
 * organization of the hosted service, whose identity provider sends the browser back to its own
 * callback address.
 */

/** Where sign-in runs and where it keeps its half of the state. */
export interface SignInEnv {
    readonly origin: string;
    readonly storage: Storage;
}

/** How one kind of sign-in starts and where it ends. */
interface Start {
    readonly path: string;
    readonly body: Readonly<Record<string, unknown>>;
    readonly finishPath: FinishPath;
    /** The place's callback address, which the identity provider sends the browser back to. */
    readonly callbackPath: string;
    readonly prompt?: 'login';
}

/** Starts a member's sign-in with the tenant's identity provider. */
export function beginSignIn(tenant: string | null, env: SignInEnv, base = ''): Promise<Result<string, SignInError>> {
    return begin(
        {
            path: `${base}/sign-in/start`,
            body: tenant === null ? {} : { tenant },
            finishPath: `${base}${CALLBACK_PATH}`,
            callbackPath: `${base}${CALLBACK_PATH}`,
        },
        env,
    );
}

/**
 * Starts a tenant admin's check of a new issuer and client id: a sign-in with them that asks the
 * person to sign in again, whose ID token proves the pair and never becomes a session.
 */
export function beginProof(
    issuer: string,
    clientId: string,
    env: SignInEnv,
    base = '',
): Promise<Result<string, SignInError>> {
    return begin(
        {
            path: `${base}/settings/sign-in/proof`,
            body: { issuer, client_id: clientId },
            finishPath: `${base}${PROOF_TOKEN_PATH}`,
            callbackPath: `${base}${CALLBACK_PATH}`,
            prompt: 'login',
        },
        env,
    );
}

/**
 * Starts the hosted wizard's test sign-in with the issuer and client id the owner named. The page
 * already allows the issuer's origin; the browser reads the discovery document first and tells the
 * app the token endpoint, whose origin the callback page then allows. Its ID token proves the
 * pair for the new tenant and never becomes a session.
 */
export async function beginWizardSignIn(
    issuer: string,
    env: SignInEnv,
    base: string,
): Promise<Result<string, SignInError>> {
    const discovery = await discover(issuer);
    if (!discovery.ok) {
        return discovery;
    }
    const started = await postToApp(`${base}/identity-provider/start`, {
        token_endpoint: discovery.value.tokenEndpoint,
    });
    if (!started.ok) {
        return started;
    }
    return redirectTo(
        started.value,
        discovery.value,
        { finishPath: `${base}${WIZARD_TOKEN_PATH}`, callbackPath: `${base}${CALLBACK_PATH}`, prompt: 'login' },
        env,
        issuer,
    );
}

/**
 * Asks the app for a pending sign-in, reads the issuer's discovery document, keeps the PKCE
 * verifier and the token endpoint for the callback, and returns the authorization address.
 */
async function begin(start: Start, env: SignInEnv): Promise<Result<string, SignInError>> {
    const started = await postToApp(start.path, start.body);
    if (!started.ok) {
        return started;
    }
    const issuer = stringField(started.value, 'issuer');
    if (issuer === null) {
        return fail('The app could not start the sign-in.');
    }
    const discovery = await discover(issuer);
    if (!discovery.ok) {
        return discovery;
    }
    return redirectTo(started.value, discovery.value, start, env, issuer);
}

/**
 * Keeps the PKCE verifier and the token endpoint for the callback, and returns the authorization
 * address for the pending sign-in the app started.
 */
async function redirectTo(
    started: Readonly<Record<string, unknown>>,
    discovery: Discovery,
    start: Pick<Start, 'finishPath' | 'callbackPath' | 'prompt'>,
    env: SignInEnv,
    issuer: string,
): Promise<Result<string, SignInError>> {
    const state = stringField(started, 'state');
    const nonce = stringField(started, 'nonce');
    const clientId = stringField(started, 'client_id');
    const scopes = stringsField(started, 'scopes');
    if (state === null || nonce === null || clientId === null || scopes === null) {
        return fail('The app could not start the sign-in.');
    }
    if (stringField(started, 'issuer') !== issuer) {
        return fail('The app started a sign-in with another issuer. Start again.');
    }
    const verifier = newVerifier();
    const redirectUri = new URL(start.callbackPath, env.origin).toString();
    savePendingSignIn(env.storage, {
        verifier,
        tokenEndpoint: discovery.tokenEndpoint,
        clientId,
        redirectUri,
        finishPath: start.finishPath,
        startedAtSeconds: nowSeconds(),
    });
    const request = {
        authorizationEndpoint: discovery.authorizationEndpoint,
        clientId,
        redirectUri,
        scopes,
        state,
        nonce,
        challenge: await challengeOf(verifier),
    };
    return ok(authorizationUrl(start.prompt === undefined ? request : { ...request, prompt: start.prompt }));
}

/**
 * Trades the code for an ID token at the identity provider, then gives the app the token with
 * the `state` it came back with, at the path the start named. Returns where to go next.
 */
export async function finishSignIn(query: URLSearchParams, env: SignInEnv): Promise<Result<string, SignInError>> {
    const providerError = query.get('error');
    if (providerError !== null) {
        return fail(`The identity provider refused the sign-in (${providerError}).`);
    }
    const pending = takePendingSignIn(env.storage, nowSeconds());
    if (pending === null) {
        return fail('No sign-in is in progress in this tab, or it took too long. Start again.');
    }
    const code = query.get('code');
    if (code === null || code === '') {
        return fail('The identity provider sent no authorization code.');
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
    const finished = await postToApp(pending.finishPath, { state: query.get('state') ?? '', id_token: idToken.value });
    if (!finished.ok) {
        return finished;
    }
    const location = stringField(finished.value, 'location');
    return location !== null && location.startsWith('/') && !location.startsWith('//')
        ? ok(location)
        : fail('The app did not say where to go next.');
}
