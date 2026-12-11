// What the owner worker does with an unlocked vault: open or make it, check the roster and the join
// requests against its pins, approve, re-pin. It runs in the worker only; nothing here reaches the
// page but the replies.
import { createOwner, OwnerVault, readCacheToml } from '../wasm/oxabl_cache_web_crypto.js';
import { objectOf, parseJson } from '../sign-in/decode';
import { CACHE_TOML_BYTES_MAX, ROSTER_ATTEMPTS_MAX } from './limits';
import {
    type ChosenRole,
    type PassReport,
    pinsOf,
    type Review,
    type ReviewedRequest,
    type SignInPair,
    type VaultFacts,
    type WorkerReply,
    type WorkerRequest,
} from './messages';
import { type Failure, type JoinList, type ListedRequest, OwnerRoutes, type Stored } from './routes';

export const ROSTER_REFUSED =
    "The roster the server holds is not signed by this cache's owner key, or is older than one this vault has seen. The dashboard refused it and changed nothing.";
export const STALE_TWICE =
    'Another owner published a roster twice while this one was being prepared. Nothing was added. Reload and try again.';
export const PINS_DIFFER =
    "The tenant's sign-in no longer matches the issuer and client id this vault pins, so this vault approves nothing. Re-pin it with the client id from your identity provider.";
const NO_ISSUER =
    'This vault pins no sign-in issuer, so the dashboard cannot check a join request with it. Approve with the CLI.';
const NOT_OPENED = 'The vault did not open. Check the passphrase.';
const OTHER_CACHE = 'This vault belongs to another cache, so it is not used here.';
const NO_VAULT_STORED = 'No owner vault is stored for you on this cache.';
const NO_ROSTER = 'The cache has no roster yet.';
const NOT_UNLOCKED = 'No vault is unlocked.';
/**
 * The cache a placeholder key is made for. The server takes no cache without an owner key, and an
 * owner vault names its cache, so the first key of a new cache is one that nobody keeps.
 */
const PLACEHOLDER_CACHE = 'c_00000000000000000000000000';
const PLACEHOLDER_ISSUER = 'https://placeholder.invalid';

interface Unlocked {
    readonly vault: OwnerVault;
    readonly routes: OwnerRoutes;
    facts: VaultFacts;
}

interface Outcome {
    readonly id: string;
    readonly label: string;
    readonly decision: 'approved' | 'waiting' | 'rejected';
    readonly reason: string | null;
}

function failed(message: string): WorkerReply {
    return { kind: 'failed', message };
}

function withoutSlash(address: string): string {
    return address.endsWith('/') ? address.slice(0, -1) : address;
}

/** The vault's summary, as the WebAssembly build wrote it, with the version the server keeps. */
function factsOf(vault: OwnerVault, version: number): VaultFacts | null {
    const summary = objectOf(parseJson(vault.summary()));
    const [tenant, cache, signingKey, clientId] = ['tenant', 'cache', 'signing_key', 'client_id'].map(
        (name) => summary?.[name],
    );
    const issuer = summary?.['issuer'];
    const highWater = summary?.['high_water'];
    if (
        typeof tenant !== 'string' ||
        typeof cache !== 'string' ||
        typeof signingKey !== 'string' ||
        typeof clientId !== 'string' ||
        (typeof issuer !== 'string' && issuer !== null) ||
        typeof highWater !== 'number'
    ) {
        return null;
    }
    return { tenant, cache, signingKey, issuer, clientId, highWater, version };
}

function outcomesOf(text: string): Outcome[] {
    const list = parseJson(text);
    if (!Array.isArray(list)) {
        throw new Error('the owner module returned outcomes that are not a list');
    }
    return list.map((item) => {
        const source = objectOf(item);
        const [id, label, decision, reason] = ['id', 'label', 'decision', 'reason'].map((name) => source?.[name]);
        if (
            typeof id !== 'string' ||
            typeof label !== 'string' ||
            (decision !== 'approved' && decision !== 'waiting' && decision !== 'rejected')
        ) {
            throw new Error('the owner module returned an outcome that is not valid');
        }
        return { id, label, decision, reason: typeof reason === 'string' ? reason : null };
    });
}

function nowSeconds(): number {
    return Math.floor(Date.now() / 1000);
}

interface Fresh {
    readonly roster: Stored;
    readonly list: JoinList;
}

/** Holds at most one unlocked vault, in a closure, so no module-level state exists. */
export function createSession(): (request: WorkerRequest) => Promise<WorkerReply> {
    let current: Unlocked | null = null;

    const lock = (): void => {
        current?.vault.free();
        current = null;
    };

    const pinsMatch = (unlocked: Unlocked, expected: SignInPair): string | null => {
        const { issuer, clientId } = unlocked.facts;
        if (issuer === null) {
            return NO_ISSUER;
        }
        const same = withoutSlash(issuer) === withoutSlash(expected.issuer) && clientId === expected.clientId;
        return same ? null : PINS_DIFFER;
    };

    /** Reads the roster and the pending requests, and refuses a roster the vault does not trust. */
    const readFresh = async (
        unlocked: Unlocked,
    ): Promise<{ ok: true; fresh: Fresh } | { ok: false; reply: WorkerReply }> => {
        const [roster, list] = await Promise.all([unlocked.routes.roster(), unlocked.routes.joinRequests()]);
        if (!roster.ok) {
            return { ok: false, reply: failed(roster.error.status === 404 ? NO_ROSTER : roster.error.message) };
        }
        if (!list.ok) {
            return { ok: false, reply: failed(list.error.message) };
        }
        try {
            unlocked.vault.verifyRoster(roster.value.bytes);
        } catch {
            return { ok: false, reply: failed(ROSTER_REFUSED) };
        }
        return { ok: true, fresh: { roster: roster.value, list: list.value } };
    };

    const decide = (unlocked: Unlocked, fresh: Fresh, jwks: Uint8Array, chosen: readonly ChosenRole[]) => {
        const result = unlocked.vault.approve(
            fresh.roster.bytes,
            jwks,
            fresh.list.forwarded,
            '[]',
            JSON.stringify(chosen),
            nowSeconds(),
        );
        try {
            const version = result.version;
            return {
                outcomes: outcomesOf(result.outcomes),
                roster: result.roster ?? null,
                version: version === undefined ? null : Number(version),
            };
        } finally {
            result.free();
        }
    };

    const review = async (unlocked: Unlocked, jwks: Uint8Array | null, expected: SignInPair): Promise<WorkerReply> => {
        const mismatch = pinsMatch(unlocked, expected);
        if (mismatch !== null) {
            return failed(mismatch);
        }
        const read = await readFresh(unlocked);
        if (!read.ok) {
            return read.reply;
        }
        const { fresh } = read;
        const rosterVersion = fresh.roster.version;
        const unchecked = (request: ListedRequest): ReviewedRequest => ({
            ...request,
            verdict: 'unchecked',
            reason: null,
        });
        if (jwks === null || fresh.list.requests.length === 0) {
            return { kind: 'review', review: { rosterVersion, requests: fresh.list.requests.map(unchecked) } };
        }
        const outcomes = new Map(decide(unlocked, fresh, jwks, []).outcomes.map((outcome) => [outcome.id, outcome]));
        const requests = fresh.list.requests.map((request): ReviewedRequest => {
            const outcome = outcomes.get(request.id);
            if (outcome === undefined) {
                return unchecked(request);
            }
            return outcome.decision === 'rejected'
                ? { ...request, verdict: 'rejected', reason: outcome.reason ?? 'the sign-in did not verify' }
                : { ...request, verdict: 'verified', reason: null };
        });
        const answer: Review = { rosterVersion, requests };
        return { kind: 'review', review: answer };
    };

    /**
     * Signs and publishes the next roster. A stale `If-Match` means another owner published first:
     * everything is read again and the pass runs once more, and a second miss stops.
     */
    const publish = async (
        unlocked: Unlocked,
        jwks: Uint8Array,
        chosen: readonly ChosenRole[],
        csrf: string,
    ): Promise<{ ok: true; outcomes: Outcome[]; version: number | null } | { ok: false; reply: WorkerReply }> => {
        for (let attempt = 1; attempt <= ROSTER_ATTEMPTS_MAX; attempt += 1) {
            const read = await readFresh(unlocked);
            if (!read.ok) {
                return read;
            }
            const approval = decide(unlocked, read.fresh, jwks, chosen);
            if (approval.roster === null) {
                return { ok: true, outcomes: approval.outcomes, version: null };
            }
            const put = await unlocked.routes.putRoster(read.fresh.roster.version, approval.roster, csrf);
            if (put.ok) {
                return { ok: true, outcomes: approval.outcomes, version: approval.version };
            }
            if (!isStale(put.error)) {
                return { ok: false, reply: failed(put.error.message) };
            }
        }
        return { ok: false, reply: failed(STALE_TWICE) };
    };

    const markRequests = async (unlocked: Unlocked, outcomes: readonly Outcome[], csrf: string): Promise<string[]> => {
        const decided = outcomes.filter(
            (outcome): outcome is Outcome & { decision: 'approved' | 'rejected' } => outcome.decision !== 'waiting',
        );
        const results = await Promise.all(
            decided.map(async (outcome) => unlocked.routes.decide(outcome.id, outcome.decision, csrf)),
        );
        const problems: string[] = [];
        results.forEach((result, index) => {
            const outcome = decided[index];
            if (!result.ok && result.error.status !== 409 && outcome !== undefined) {
                problems.push(`Could not mark ${outcome.label} as ${outcome.decision}: ${result.error.message}`);
            }
        });
        return problems;
    };

    /** Raises the vault's mark to the published roster and stores the next vault version. */
    const saveVault = async (unlocked: Unlocked, version: number, csrf: string): Promise<string | null> => {
        let sealed: Uint8Array;
        try {
            sealed = unlocked.vault.advance(BigInt(version));
        } catch (error: unknown) {
            return `The roster is published, but the vault could not be sealed again: ${String(error)}`;
        }
        const next = unlocked.facts.version + 1;
        const saved = await unlocked.routes.putVault({ version: next, bytes: sealed }, csrf);
        if (!saved.ok) {
            return `The roster is published, but the vault could not be saved: ${saved.error.message}`;
        }
        unlocked.facts = { ...unlocked.facts, version: next, highWater: version };
        return null;
    };

    const approve = async (
        unlocked: Unlocked,
        request: Extract<WorkerRequest, { kind: 'approve' }>,
    ): Promise<WorkerReply> => {
        const mismatch = pinsMatch(unlocked, request.expected);
        if (mismatch !== null) {
            return failed(mismatch);
        }
        const done = await publish(unlocked, request.jwks, request.chosen, request.csrf);
        if (!done.ok) {
            return done.reply;
        }
        const problems = await markRequests(unlocked, done.outcomes, request.csrf);
        if (done.version !== null) {
            const problem = await saveVault(unlocked, done.version, request.csrf);
            if (problem !== null) {
                problems.push(problem);
            }
        }
        const report: PassReport = {
            added: done.outcomes.filter((outcome) => outcome.decision === 'approved').map((outcome) => outcome.label),
            rejected: done.outcomes.filter((outcome) => outcome.decision === 'rejected').length,
            rosterVersion: done.version,
            problems,
            vaultVersion: unlocked.facts.version,
        };
        return { kind: 'approved', report };
    };

    const unlock = async (cache: string, passphrase: string, base: string): Promise<WorkerReply> => {
        lock();
        const routes = new OwnerRoutes(cache, base);
        const stored = await routes.vault();
        if (!stored.ok) {
            return failed(stored.error.status === 404 ? NO_VAULT_STORED : stored.error.message);
        }
        let vault: OwnerVault;
        try {
            vault = OwnerVault.open(stored.value.bytes, passphrase);
        } catch (error: unknown) {
            return failed(`${NOT_OPENED} (${String(error)})`);
        }
        const facts = factsOf(vault, stored.value.version);
        if (facts === null || facts.cache !== cache) {
            vault.free();
            return failed(facts === null ? 'The vault summary is not valid.' : OTHER_CACHE);
        }
        current = { vault, routes, facts };
        return { kind: 'vault', facts };
    };

    /**
     * Makes the cache's first owner. The vault is stored first, so the new identity is kept
     * whatever happens next; then the key is registered and the first roster published.
     */
    const create = async (request: Extract<WorkerRequest, { kind: 'create' }>): Promise<WorkerReply> => {
        lock();
        const routes = new OwnerRoutes(request.cache, request.base);
        const made = createOwner(
            request.tenant,
            request.cache,
            request.pair.issuer,
            request.label,
            request.pair.clientId,
        );
        try {
            const existing = await routes.vault();
            if (!existing.ok && existing.error.status !== 404) {
                return failed(existing.error.message);
            }
            const version = existing.ok ? existing.value.version + 1 : 1;
            const stored = await routes.putVault({ version, bytes: made.vault }, request.csrf);
            if (!stored.ok) {
                return failed(stored.error.message);
            }
            const problem = await publishFirstRoster(routes, made.signingKey, made.roster, request.csrf);
            const vault = OwnerVault.open(made.vault, made.passphrase);
            const facts = factsOf(vault, version);
            if (facts === null) {
                vault.free();
                return failed('The vault summary is not valid.');
            }
            current = { vault, routes, facts };
            return { kind: 'created', facts, passphrase: made.passphrase, problem };
        } finally {
            made.free();
        }
    };

    /** Pins the pair the owner gave and stores the vault again; a failure locks the vault. */
    const repin = async (unlocked: Unlocked, pair: SignInPair, csrf: string): Promise<WorkerReply> => {
        let sealed: Uint8Array;
        try {
            sealed = unlocked.vault.repin(pair.issuer, pair.clientId);
        } catch (error: unknown) {
            return failed(String(error));
        }
        const next = unlocked.facts.version + 1;
        const saved = await unlocked.routes.putVault({ version: next, bytes: sealed }, csrf);
        if (!saved.ok) {
            lock();
            return failed(`The re-pinned vault could not be saved, so it is locked again: ${saved.error.message}`);
        }
        const facts = factsOf(unlocked.vault, next);
        if (facts === null) {
            lock();
            return failed('The vault summary is not valid.');
        }
        unlocked.facts = facts;
        return { kind: 'vault', facts };
    };

    return async (request) => {
        if (request.kind === 'placeholder') {
            return placeholder(request.tenant);
        }
        if (request.kind === 'readCacheToml') {
            return cacheToml(request.text);
        }
        if (request.kind === 'lock') {
            lock();
            return { kind: 'locked' };
        }
        if (request.kind === 'unlock') {
            return unlock(request.cache, request.passphrase, request.base);
        }
        if (request.kind === 'create') {
            return create(request);
        }
        const unlocked = current;
        if (unlocked === null) {
            return failed(NOT_UNLOCKED);
        }
        switch (request.kind) {
            case 'review':
                return review(unlocked, request.jwks, request.expected);
            case 'approve':
                return approve(unlocked, request);
            case 'repin':
                return repin(unlocked, request.pair, request.csrf);
        }
    };
}

/** The pins of a `.oxabl/cache.toml`, read by the client's own parser, or its reason to refuse the file. */
function cacheToml(text: string): WorkerReply {
    if (text.length > CACHE_TOML_BYTES_MAX) {
        return failed('The file is too large to be a cache.toml.');
    }
    let read: string;
    try {
        read = readCacheToml(text);
    } catch (error: unknown) {
        return failed(error instanceof Error ? error.message : String(error));
    }
    const source = objectOf(parseJson(read));
    const pins =
        source === null
            ? null
            : pinsOf({
                  tenant: source['tenant'],
                  cache: source['cache'],
                  issuer: source['issuer'],
                  clientId: source['client_id'],
              });
    return pins === null ? failed('The cache.toml reader answered something else.') : { kind: 'pins', pins };
}

/** A new owner's public key; its vault, passphrase and roster are freed unread. */
function placeholder(tenant: string): WorkerReply {
    const made = createOwner(tenant, PLACEHOLDER_CACHE, PLACEHOLDER_ISSUER, 'placeholder', null);
    try {
        return { kind: 'placeholder', key: made.signingKey };
    } finally {
        made.free();
    }
}

/** Registers the new owner's key and publishes roster 1; the words of the step that failed, if one did. */
async function publishFirstRoster(
    routes: OwnerRoutes,
    signingKey: string,
    roster: Uint8Array,
    csrf: string,
): Promise<string | null> {
    const registered = await routes.addOwnerKey(signingKey, csrf);
    if (!registered.ok) {
        return `The vault is stored, but the owner key could not be registered: ${registered.error.message}`;
    }
    const published = await routes.putRoster(0, roster, csrf);
    return published.ok
        ? null
        : `The vault and the owner key are stored, but the first roster could not be published: ${published.error.message}`;
}

function isStale(failure: Failure): boolean {
    return failure.status === 409 || failure.status === 412;
}
