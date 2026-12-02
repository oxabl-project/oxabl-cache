import { objectOf, parseJson, stringField } from './decode';
import { PENDING_SIGN_IN_AGE_SECONDS_MAX } from './limits';

const PENDING_KEY = 'oxabl-cache.sign-in';

/**
 * The browser's half of a sign-in: the PKCE verifier and where to trade the code. The app keeps
 * the other half, `state` and `nonce`, in its session.
 */
export interface PendingSignIn {
    readonly verifier: string;
    readonly tokenEndpoint: string;
    readonly clientId: string;
    readonly redirectUri: string;
    readonly startedAtSeconds: number;
}

export function nowSeconds(): number {
    return Math.floor(Date.now() / 1000);
}

export function savePendingSignIn(storage: Storage, pending: PendingSignIn): void {
    storage.setItem(PENDING_KEY, JSON.stringify(pending));
}

/** Returns the pending sign-in and removes it, so a callback address works once. */
export function takePendingSignIn(storage: Storage, now: number): PendingSignIn | null {
    const stored = objectOf(parseJson(storage.getItem(PENDING_KEY) ?? ''));
    storage.removeItem(PENDING_KEY);
    const verifier = stringField(stored, 'verifier');
    const tokenEndpoint = stringField(stored, 'tokenEndpoint');
    const clientId = stringField(stored, 'clientId');
    const redirectUri = stringField(stored, 'redirectUri');
    const startedAtSeconds = stored?.['startedAtSeconds'];
    if (
        verifier === null ||
        tokenEndpoint === null ||
        clientId === null ||
        redirectUri === null ||
        typeof startedAtSeconds !== 'number' ||
        now - startedAtSeconds > PENDING_SIGN_IN_AGE_SECONDS_MAX
    ) {
        return null;
    }
    return { verifier, tokenEndpoint, clientId, redirectUri, startedAtSeconds };
}
