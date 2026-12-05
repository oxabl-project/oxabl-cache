/** What the sign-in settings page and its panels read from the server. */

/** A panel's data from the server, or why the server could not give it. */
export type Panel<T> = { status: 'ready'; value: T } | { status: 'failed'; message: string };

export interface SignInPair {
    issuer: string;
    client_id: string;
    /** Each flow's client; `null` from a server older than flow client ids. */
    clients: SignInClients | null;
}

export type Flow = 'device' | 'loopback';

export interface SignInClients {
    device: SignInClient;
    loopback: SignInClient;
}

/** A flow's client id, whether the server accepts it yet, and whether it has a secret (never the secret). */
export interface SignInClient {
    client_id: string;
    state: 'active' | 'pending' | 'held';
    /** Unix seconds, while the id waits for the first sign-in with it. */
    pending_until: number | null;
    secret_set: boolean;
}

export interface Issuer {
    issuer: string;
    shape: string;
    audiences: string[];
    /** The claim every ID token of the issuer must carry; the server never shows its value. */
    required_claim: { claim: string } | null;
    token_endpoint_origin: string | null;
    jwks_uri_origin: string | null;
    created_at: number;
}

export interface Grant {
    cache: string | null;
    scopes: string[];
}

export interface AccessPolicy {
    name: string;
    issuer: string;
    claim: string;
    grants: Grant[];
    created_at: number;
}

export interface CacheChoice {
    id: string;
    display_name: string;
}

export interface Identity {
    name: string | null;
    email: string | null;
    subject: string;
}

/** A proof that came back for a new pair and waits for the admin's word. */
export interface WaitingProof {
    issuer: string;
    client_id: string;
    identity: Identity;
}

export const SETTINGS_PATH = '/settings/sign-in';

/** The settings page of a place: `base` is empty self-hosted, `/orgs/{id}` in an organization. */
export function settingsPath(base: string): string {
    return `${base}${SETTINGS_PATH}`;
}
