import { postToApp } from './app';
import { stringField, stringsField } from './decode';
import { authorizationUrl, challengeOf, discover, exchangeCode, newVerifier } from './oidc';
import { nowSeconds, savePendingSignIn, takePendingSignIn } from './pending';
import { fail, ok, type Result, type SignInError } from './result';

export const CALLBACK_PATH = '/sign-in/callback';

/** Where sign-in runs and where it keeps its half of the state. */
export interface SignInEnv {
    readonly origin: string;
    readonly storage: Storage;
}

/**
 * Asks the app for a pending sign-in, reads the issuer's discovery document, keeps the PKCE
 * verifier and the token endpoint for the callback, and returns the authorization address.
 */
export async function beginSignIn(tenant: string | null, env: SignInEnv): Promise<Result<string, SignInError>> {
    const started = await postToApp('/sign-in/start', tenant === null ? {} : { tenant });
    if (!started.ok) {
        return started;
    }
    const state = stringField(started.value, 'state');
    const nonce = stringField(started.value, 'nonce');
    const issuer = stringField(started.value, 'issuer');
    const clientId = stringField(started.value, 'client_id');
    const scopes = stringsField(started.value, 'scopes');
    if (state === null || nonce === null || issuer === null || clientId === null || scopes === null) {
        return fail('The app could not start the sign-in.');
    }
    const discovery = await discover(issuer);
    if (!discovery.ok) {
        return discovery;
    }
    const verifier = newVerifier();
    const redirectUri = new URL(CALLBACK_PATH, env.origin).toString();
    savePendingSignIn(env.storage, {
        verifier,
        tokenEndpoint: discovery.value.tokenEndpoint,
        clientId,
        redirectUri,
        startedAtSeconds: nowSeconds(),
    });
    return ok(
        authorizationUrl({
            authorizationEndpoint: discovery.value.authorizationEndpoint,
            clientId,
            redirectUri,
            scopes,
            state,
            nonce,
            challenge: await challengeOf(verifier),
        }),
    );
}

/**
 * Trades the code for an ID token at the identity provider, then gives the app the token with
 * the `state` it came back with. Returns where to go next.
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
    const finished = await postToApp(CALLBACK_PATH, { state: query.get('state') ?? '', id_token: idToken.value });
    if (!finished.ok) {
        return finished;
    }
    const location = stringField(finished.value, 'location');
    return location !== null && location.startsWith('/') && !location.startsWith('//')
        ? ok(location)
        : fail('The app did not say where to go next.');
}
