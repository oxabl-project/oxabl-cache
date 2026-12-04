import { isPlaceBase } from '../place';
import { objectOf, parseJson, stringField } from './decode';
import { PENDING_SIGN_IN_AGE_SECONDS_MAX } from './limits';

const PENDING_KEY = 'oxabl-cache.sign-in';

/**
 * Where the browser takes the ID token: a sign-in starts a session, a check proves a new pair, and
 * the hosted wizard's test sign-in proves the pair of a new tenant. Each is a place's: at the root,
 * or under an organization (`/orgs/{id}`).
 */
export const FINISH_PATHS = ['/sign-in/callback', '/settings/sign-in/proof/token', '/identity-provider/token'] as const;
export type FinishPath = string;

/** `value` when it is one of the finish paths of a place, else `null`. */
export function finishPathOf(value: unknown): FinishPath | null {
    if (typeof value !== 'string') {
        return null;
    }
    const suffix = FINISH_PATHS.find((path) => value.endsWith(path));
    return suffix !== undefined && isPlaceBase(value.slice(0, value.length - suffix.length)) ? value : null;
}

/**
 * The browser's half of a sign-in: the PKCE verifier and where to trade the code. The app keeps
 * the other half, `state` and `nonce`, in its session.
 */
export interface PendingSignIn {
    readonly verifier: string;
    readonly tokenEndpoint: string;
    readonly clientId: string;
    readonly redirectUri: string;
    readonly finishPath: FinishPath;
    readonly startedAtSeconds: number;
}

export function nowSeconds(): number {
    return Math.floor(Date.now() / 1000);
}

export function savePendingSignIn(storage: Storage, pending: PendingSignIn): void {
    storage.setItem(PENDING_KEY, JSON.stringify(pending));
}

/** Where the pending sign-in will take its ID token, leaving it in place; `null` without one. */
export function pendingFinishPath(storage: Storage): FinishPath | null {
    return finishPathOf(objectOf(parseJson(storage.getItem(PENDING_KEY) ?? ''))?.['finishPath']);
}

/** Returns the pending sign-in and removes it, so a callback address works once. */
export function takePendingSignIn(storage: Storage, now: number): PendingSignIn | null {
    const stored = objectOf(parseJson(storage.getItem(PENDING_KEY) ?? ''));
    storage.removeItem(PENDING_KEY);
    const verifier = stringField(stored, 'verifier');
    const tokenEndpoint = stringField(stored, 'tokenEndpoint');
    const clientId = stringField(stored, 'clientId');
    const redirectUri = stringField(stored, 'redirectUri');
    const finishPath = finishPathOf(stored?.['finishPath']);
    const startedAtSeconds = stored?.['startedAtSeconds'];
    if (
        verifier === null ||
        tokenEndpoint === null ||
        clientId === null ||
        redirectUri === null ||
        finishPath === null ||
        typeof startedAtSeconds !== 'number' ||
        now - startedAtSeconds > PENDING_SIGN_IN_AGE_SECONDS_MAX
    ) {
        return null;
    }
    return { verifier, tokenEndpoint, clientId, redirectUri, finishPath, startedAtSeconds };
}
