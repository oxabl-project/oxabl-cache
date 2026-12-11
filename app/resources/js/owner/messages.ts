// The messages between the page and the owner worker. Both sides import this file, so neither
// reads a message any other way. The worker answers with public facts only: the vault and the ID
// tokens of join requests stay in it, and the passphrase leaves it once, when it makes a new owner.
import { isPlaceBase } from '../place';
import { OWNER_MESSAGE_BYTES_MAX } from './limits';

export type JoiningRole = 'reader' | 'developer';

export interface ChosenRole {
    readonly id: string;
    readonly role: JoiningRole;
}

/** An issuer and client id: what the vault pins, or what the tenant signs in with. */
export interface SignInPair {
    readonly issuer: string;
    readonly clientId: string;
}

/** The pins of a repository's `.oxabl/cache.toml`, as the client reads the file. */
export interface RepoPins {
    readonly tenant: string;
    readonly cache: string;
    /** `[login] issuer`, as a vault pins it; `null` when the file has no `[login]` table. */
    readonly issuer: string | null;
    /**
     * The client id join tokens carry: `loopback_client_id`, else `client_id`; `null` when the file
     * names neither, which is the tenant's default audience.
     */
    readonly clientId: string | null;
}

/**
 * `base` is where the cache's owner routes are: empty in a self-hosted install, `/orgs/{id}` in an
 * organization of the hosted service.
 */
export type WorkerRequest =
    | { readonly kind: 'unlock'; readonly cache: string; readonly passphrase: string; readonly base: string }
    | {
          readonly kind: 'create';
          readonly tenant: string;
          readonly cache: string;
          readonly label: string;
          readonly pair: SignInPair;
          readonly csrf: string;
          readonly base: string;
      }
    /** Reads the roster and the requests; checks each request when `jwks` is there. */
    | { readonly kind: 'review'; readonly jwks: Uint8Array | null; readonly expected: SignInPair }
    | {
          readonly kind: 'approve';
          readonly jwks: Uint8Array;
          readonly chosen: readonly ChosenRole[];
          readonly expected: SignInPair;
          readonly csrf: string;
      }
    | { readonly kind: 'repin'; readonly pair: SignInPair; readonly csrf: string }
    /** A public key for a new cache, whose private half the worker drops at once. */
    | { readonly kind: 'placeholder'; readonly tenant: string }
    /** Reads a `.oxabl/cache.toml` with the client's parser. */
    | { readonly kind: 'readCacheToml'; readonly text: string }
    | { readonly kind: 'lock' };

export interface RequestMessage {
    readonly id: number;
    readonly request: WorkerRequest;
}

/** The public part of an unlocked vault, and the version the server keeps. */
export interface VaultFacts {
    readonly tenant: string;
    readonly cache: string;
    readonly signingKey: string;
    readonly issuer: string | null;
    readonly clientId: string;
    readonly highWater: number;
    readonly version: number;
}

/** `verified` passed the owner's own check, `unchecked` was not checked. */
export type Verdict = 'verified' | 'rejected' | 'unchecked';

export interface ReviewedRequest {
    readonly id: string;
    readonly label: string;
    readonly descriptor: string;
    readonly createdAt: number;
    readonly verdict: Verdict;
    readonly reason: string | null;
}

export interface Review {
    readonly rosterVersion: number;
    readonly requests: readonly ReviewedRequest[];
}

export interface PassReport {
    readonly added: readonly string[];
    readonly rejected: number;
    readonly rosterVersion: number | null;
    readonly problems: readonly string[];
    readonly vaultVersion: number;
}

export type WorkerReply =
    | { readonly kind: 'vault'; readonly facts: VaultFacts }
    /**
     * The new owner's vault is stored; `problem` names a later step that failed, so the owner
     * still keeps the passphrase of the stored vault.
     */
    | {
          readonly kind: 'created';
          readonly facts: VaultFacts;
          readonly passphrase: string;
          readonly problem: string | null;
      }
    | { readonly kind: 'review'; readonly review: Review }
    | { readonly kind: 'approved'; readonly report: PassReport }
    /** The placeholder key, as 64 lowercase hex characters. */
    | { readonly kind: 'placeholder'; readonly key: string }
    | { readonly kind: 'pins'; readonly pins: RepoPins }
    | { readonly kind: 'locked' }
    | { readonly kind: 'failed'; readonly message: string };

export interface ReplyMessage {
    readonly id: number;
    readonly reply: WorkerReply;
}

type Source = Readonly<Record<string, unknown>>;

function recordOf(value: unknown): Source | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Source) : null;
}

function text(source: Source, name: string): string | null {
    const value = source[name];
    return typeof value === 'string' ? value : null;
}

function whole(source: Source, name: string): number | null {
    const value = source[name];
    return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null;
}

function bytes(source: Source, name: string): Uint8Array | null {
    const value = source[name];
    return value instanceof Uint8Array ? value : null;
}

function pairOf(value: unknown): SignInPair | null {
    const source = recordOf(value);
    const issuer = source === null ? null : text(source, 'issuer');
    const clientId = source === null ? null : text(source, 'clientId');
    return issuer === null || clientId === null ? null : { issuer, clientId };
}

function chosenOf(value: unknown): ChosenRole[] | null {
    if (!Array.isArray(value)) {
        return null;
    }
    const chosen: ChosenRole[] = [];
    for (const item of value) {
        const source = recordOf(item);
        const id = source === null ? null : text(source, 'id');
        const role = source === null ? null : text(source, 'role');
        if (id === null || (role !== 'reader' && role !== 'developer')) {
            return null;
        }
        chosen.push({ id, role });
    }
    return chosen;
}

/** The `base` of a request: empty, or `/orgs/{id}`; anything else is refused. */
function placeBaseOf(source: Source): string | null {
    const base = source['base'];
    return typeof base === 'string' && isPlaceBase(base) ? base : null;
}

function requestOf(source: Source): WorkerRequest | null {
    switch (source['kind']) {
        case 'lock':
            return { kind: 'lock' };
        case 'unlock': {
            const cache = text(source, 'cache');
            const passphrase = text(source, 'passphrase');
            const base = placeBaseOf(source);
            return cache === null || passphrase === null || base === null
                ? null
                : { kind: 'unlock', cache, passphrase, base };
        }
        case 'create': {
            const [tenant, cache, label, csrf] = ['tenant', 'cache', 'label', 'csrf'].map((name) => text(source, name));
            const pair = pairOf(source['pair']);
            const base = placeBaseOf(source);
            return tenant == null || cache == null || label == null || csrf == null || pair === null || base === null
                ? null
                : { kind: 'create', tenant, cache, label, pair, csrf, base };
        }
        case 'review': {
            const jwks = source['jwks'] === null ? null : bytes(source, 'jwks');
            const expected = pairOf(source['expected']);
            return expected === null || (jwks === null && source['jwks'] !== null)
                ? null
                : { kind: 'review', jwks, expected };
        }
        case 'approve': {
            const jwks = bytes(source, 'jwks');
            const chosen = chosenOf(source['chosen']);
            const expected = pairOf(source['expected']);
            const csrf = text(source, 'csrf');
            return jwks === null || chosen === null || expected === null || csrf === null
                ? null
                : { kind: 'approve', jwks, chosen, expected, csrf };
        }
        case 'repin': {
            const pair = pairOf(source['pair']);
            const csrf = text(source, 'csrf');
            return pair === null || csrf === null ? null : { kind: 'repin', pair, csrf };
        }
        case 'placeholder': {
            const tenant = text(source, 'tenant');
            return tenant === null ? null : { kind: 'placeholder', tenant };
        }
        case 'readCacheToml': {
            const toml = text(source, 'text');
            return toml === null ? null : { kind: 'readCacheToml', text: toml };
        }
        default:
            return null;
    }
}

export function decodeRequestMessage(data: unknown): RequestMessage | null {
    const source = recordOf(data);
    const id = source === null ? null : whole(source, 'id');
    const request = source === null ? null : recordOf(source['request']);
    const decoded = request === null ? null : requestOf(request);
    return id === null || decoded === null ? null : { id, request: decoded };
}

/** The size of a request's payload; a message above `OWNER_MESSAGE_BYTES_MAX` is refused. */
export function requestBytes(request: WorkerRequest): number {
    switch (request.kind) {
        case 'unlock':
            return request.passphrase.length + request.cache.length + request.base.length;
        case 'create':
            return (
                request.tenant.length +
                request.cache.length +
                request.label.length +
                request.base.length +
                pairBytes(request.pair)
            );
        case 'review':
            return (request.jwks?.length ?? 0) + pairBytes(request.expected);
        case 'approve':
            return request.jwks.length + JSON.stringify(request.chosen).length + pairBytes(request.expected);
        case 'repin':
            return pairBytes(request.pair);
        case 'placeholder':
            return request.tenant.length;
        case 'readCacheToml':
            return request.text.length;
        case 'lock':
            return 0;
    }
}

function pairBytes(pair: SignInPair): number {
    return pair.issuer.length + pair.clientId.length;
}

export function fitsMessage(request: WorkerRequest): boolean {
    return requestBytes(request) <= OWNER_MESSAGE_BYTES_MAX;
}

function factsOf(value: unknown): VaultFacts | null {
    const source = recordOf(value);
    if (source === null) {
        return null;
    }
    const [tenant, cache, signingKey, clientId] = ['tenant', 'cache', 'signingKey', 'clientId'].map((name) =>
        text(source, name),
    );
    const issuer = source['issuer'] === null ? null : text(source, 'issuer');
    const highWater = whole(source, 'highWater');
    const version = whole(source, 'version');
    if (
        tenant == null ||
        cache == null ||
        signingKey == null ||
        clientId == null ||
        (issuer === null && source['issuer'] !== null) ||
        highWater === null ||
        version === null
    ) {
        return null;
    }
    return { tenant, cache, signingKey, issuer, clientId, highWater, version };
}

export function pinsOf(value: unknown): RepoPins | null {
    const source = recordOf(value);
    if (source === null) {
        return null;
    }
    const [tenant, cache] = ['tenant', 'cache'].map((name) => text(source, name));
    const issuer = source['issuer'] === null ? null : text(source, 'issuer');
    const clientId = source['clientId'] === null ? null : text(source, 'clientId');
    if (
        tenant == null ||
        cache == null ||
        (issuer === null && source['issuer'] !== null) ||
        (clientId === null && source['clientId'] !== null)
    ) {
        return null;
    }
    return { tenant, cache, issuer, clientId };
}

function reviewedOf(value: unknown): ReviewedRequest | null {
    const source = recordOf(value);
    if (source === null) {
        return null;
    }
    const [id, label, descriptor] = ['id', 'label', 'descriptor'].map((name) => text(source, name));
    const createdAt = whole(source, 'createdAt');
    const verdict = source['verdict'];
    const reason = source['reason'] === null ? null : text(source, 'reason');
    if (
        id == null ||
        label == null ||
        descriptor == null ||
        createdAt === null ||
        (verdict !== 'verified' && verdict !== 'rejected' && verdict !== 'unchecked') ||
        (reason === null && source['reason'] !== null)
    ) {
        return null;
    }
    return { id, label, descriptor, createdAt, verdict, reason };
}

function reviewOf(value: unknown): Review | null {
    const source = recordOf(value);
    const rosterVersion = source === null ? null : whole(source, 'rosterVersion');
    const list = source?.['requests'];
    if (rosterVersion === null || !Array.isArray(list)) {
        return null;
    }
    const requests = list.map(reviewedOf);
    return requests.every((item) => item !== null) ? { rosterVersion, requests } : null;
}

function texts(value: unknown): string[] | null {
    return Array.isArray(value) && value.every((item) => typeof item === 'string') ? (value as string[]) : null;
}

function reportOf(value: unknown): PassReport | null {
    const source = recordOf(value);
    if (source === null) {
        return null;
    }
    const added = texts(source['added']);
    const problems = texts(source['problems']);
    const rejected = whole(source, 'rejected');
    const rosterVersion = source['rosterVersion'] === null ? null : whole(source, 'rosterVersion');
    const vaultVersion = whole(source, 'vaultVersion');
    if (
        added === null ||
        problems === null ||
        rejected === null ||
        (rosterVersion === null && source['rosterVersion'] !== null) ||
        vaultVersion === null
    ) {
        return null;
    }
    return { added, rejected, rosterVersion, problems, vaultVersion };
}

function replyOf(source: Source): WorkerReply | null {
    switch (source['kind']) {
        case 'locked':
            return { kind: 'locked' };
        case 'failed': {
            const message = text(source, 'message');
            return message === null ? null : { kind: 'failed', message };
        }
        case 'vault': {
            const facts = factsOf(source['facts']);
            return facts === null ? null : { kind: 'vault', facts };
        }
        case 'created': {
            const facts = factsOf(source['facts']);
            const passphrase = text(source, 'passphrase');
            const problem = source['problem'] === null ? null : text(source, 'problem');
            return facts === null || passphrase === null || (problem === null && source['problem'] !== null)
                ? null
                : { kind: 'created', facts, passphrase, problem };
        }
        case 'review': {
            const review = reviewOf(source['review']);
            return review === null ? null : { kind: 'review', review };
        }
        case 'approved': {
            const report = reportOf(source['report']);
            return report === null ? null : { kind: 'approved', report };
        }
        case 'placeholder': {
            const key = text(source, 'key');
            return key === null || !/^[0-9a-f]{64}$/u.test(key) ? null : { kind: 'placeholder', key };
        }
        case 'pins': {
            const pins = pinsOf(source['pins']);
            return pins === null ? null : { kind: 'pins', pins };
        }
        default:
            return null;
    }
}

export function decodeReplyMessage(data: unknown): ReplyMessage | null {
    const source = recordOf(data);
    const id = source === null ? null : whole(source, 'id');
    const reply = source === null ? null : recordOf(source['reply']);
    const decoded = reply === null ? null : replyOf(reply);
    return id === null || decoded === null ? null : { id, reply: decoded };
}
