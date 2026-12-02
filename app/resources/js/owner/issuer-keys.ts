// The signing keys of the issuer an unlocked vault pins, read by the browser from that issuer. The
// app and the cache server name nothing here.
import { objectOf, parseJson } from '../sign-in/decode';
import { err, ok, type Result } from '../sign-in/result';
import { ISSUER_DOCUMENT_BYTES_MAX, REQUEST_TIMEOUT_MS } from './limits';

const UNREADABLE = "The issuer's documents could not be read.";

async function fetchDocument(address: string): Promise<Result<Uint8Array, string>> {
    try {
        const response = await fetch(address, {
            method: 'GET',
            headers: { accept: 'application/json' },
            cache: 'no-store',
            credentials: 'omit',
            redirect: 'error',
            referrerPolicy: 'no-referrer',
            signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
        });
        if (!response.ok) {
            return err(UNREADABLE);
        }
        const body = new Uint8Array(await response.arrayBuffer());
        return body.length > ISSUER_DOCUMENT_BYTES_MAX ? err('An issuer document is too large.') : ok(body);
    } catch {
        return err(UNREADABLE);
    }
}

function withoutTrailingSlash(address: string): string {
    return address.endsWith('/') ? address.slice(0, -1) : address;
}

function httpsUrl(text: string): URL | null {
    try {
        const parsed = new URL(text);
        return parsed.protocol === 'https:' ? parsed : null;
    } catch {
        return null;
    }
}

/** The words for an address the page's policy does not let it reach. */
export function unreachable(origin: string): string {
    return `This page may not reach ${origin}, so it cannot read the keys of the issuer your vault pins. The tenant's sign-in names another issuer, or the server did not name this one. Approve with the CLI, or re-pin the vault.`;
}

/**
 * Reads the signing keys of `issuer`, which the owner's vault pins. The discovery document must
 * name that same issuer and point to an https key set. `reachable` are the origins the page's
 * policy allows: an address outside them fails here, before the browser would block it.
 */
export async function fetchIssuerKeys(
    issuer: string,
    reachable: readonly string[],
): Promise<Result<Uint8Array, string>> {
    const pinned = withoutTrailingSlash(issuer);
    const issuerUrl = httpsUrl(pinned);
    if (issuerUrl === null) {
        return err('The vault pins an issuer that is not an https address.');
    }
    if (!reachable.includes(issuerUrl.origin)) {
        return err(unreachable(issuerUrl.origin));
    }
    const discovery = await fetchDocument(`${pinned}/.well-known/openid-configuration`);
    if (!discovery.ok) {
        return discovery;
    }
    const source = objectOf(parseJson(new TextDecoder().decode(discovery.value)));
    const named = source?.['issuer'];
    const keysAddress = source?.['jwks_uri'];
    if (typeof named !== 'string' || typeof keysAddress !== 'string') {
        return err("The issuer's discovery document is not valid.");
    }
    if (withoutTrailingSlash(named) !== pinned) {
        return err('The discovery document names another issuer than the vault pins.');
    }
    const keys = httpsUrl(keysAddress);
    if (keys === null) {
        return err("The issuer's key address is not https.");
    }
    if (!reachable.includes(keys.origin)) {
        return err(unreachable(keys.origin));
    }
    return fetchDocument(keys.href);
}
