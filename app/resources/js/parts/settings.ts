/** What the sign-in settings page and its panels read from the server. */

/** A panel's data from the server, or why the server could not give it. */
export type Panel<T> = { status: 'ready'; value: T } | { status: 'failed'; message: string };

export interface SignInPair {
    issuer: string;
    client_id: string;
}

export interface Issuer {
    issuer: string;
    shape: string;
    audiences: string[];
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
