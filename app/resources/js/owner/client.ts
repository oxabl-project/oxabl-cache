// The page's end of the owner worker: it starts the worker and sends typed requests. The page
// never holds the vault or a join request's ID token; it holds this handle.
import { err, ok, type Result } from '../sign-in/result';
import workerUrl from './worker.ts?worker&url';
import { OWNER_CALL_TIMEOUT_MS } from './limits';
import {
    type ChosenRole,
    decodeReplyMessage,
    fitsMessage,
    type PassReport,
    type RepoPins,
    type RequestMessage,
    type Review,
    type SignInPair,
    type VaultFacts,
    type WorkerReply,
    type WorkerRequest,
} from './messages';

const POLICY_NAME = 'oxabl-worker';
const UNAVAILABLE = 'The owner module is not running. Unlock the vault again.';
const TIMED_OUT = 'The owner module did not answer in time. The vault is locked.';
const UNEXPECTED = 'The owner module answered something else than was asked.';

let policy: TrustedTypePolicy | undefined;

/**
 * The page requires Trusted Types for scripts, so the worker's address goes through a policy that
 * accepts the built worker's address and nothing else.
 */
function workerScript(): TrustedScriptURL | string {
    if (typeof trustedTypes === 'undefined') {
        return workerUrl;
    }
    const allowed = new URL(workerUrl, location.href).href;
    policy ??= trustedTypes.createPolicy(POLICY_NAME, {
        createScriptURL: (input) => {
            if (new URL(input, location.href).href !== allowed) {
                throw new Error("only the owner worker's address may become a script");
            }
            return allowed;
        },
    });
    return policy.createScriptURL(allowed);
}

/** The CSRF token the app left in its `XSRF-TOKEN` cookie, for the worker's changes. */
function csrfToken(): string {
    const cookie = document.cookie.split('; ').find((entry) => entry.startsWith('XSRF-TOKEN='));
    return cookie === undefined ? '' : decodeURIComponent(cookie.slice('XSRF-TOKEN='.length));
}

export interface NewOwnerInput {
    readonly tenant: string;
    readonly cache: string;
    readonly label: string;
    readonly pair: SignInPair;
}

export interface Created {
    readonly facts: VaultFacts;
    /** Shown once; the page forgets it when the owner says it is kept. */
    readonly passphrase: string;
    /** A step after the vault was stored that failed. */
    readonly problem: string | null;
}

/** The worker's calls. Every failure is a sentence for the person, never a secret. */
export interface OwnerWorker {
    readonly unlock: (cache: string, passphrase: string) => Promise<Result<VaultFacts, string>>;
    readonly create: (input: NewOwnerInput) => Promise<Result<Created, string>>;
    readonly review: (jwks: Uint8Array | null, expected: SignInPair) => Promise<Result<Review, string>>;
    readonly approve: (
        jwks: Uint8Array,
        chosen: readonly ChosenRole[],
        expected: SignInPair,
    ) => Promise<Result<PassReport, string>>;
    readonly repin: (pair: SignInPair) => Promise<Result<VaultFacts, string>>;
    /** A public key for a new cache of `tenant`, whose private half nobody keeps. */
    readonly placeholder: (tenant: string) => Promise<Result<string, string>>;
    /** The pins of a repository's `.oxabl/cache.toml`, or the client's reason to refuse it. */
    readonly readCacheToml: (text: string) => Promise<Result<RepoPins, string>>;
    /** Frees the vault in the worker and ends the worker. */
    readonly lock: () => Promise<void>;
}

type Call = (request: WorkerRequest) => Promise<Result<WorkerReply, string>>;

function caller(worker: Worker): { call: Call; stop: (reason: string) => void } {
    const pending = new Map<number, (answer: Result<WorkerReply, string>) => void>();
    let nextId = 0;
    let running = true;
    const stop = (reason: string): void => {
        running = false;
        worker.terminate();
        for (const settle of pending.values()) {
            settle(err(reason));
        }
        pending.clear();
    };
    worker.addEventListener('message', (event: MessageEvent<unknown>) => {
        const message = decodeReplyMessage(event.data);
        const settle = message === null ? undefined : pending.get(message.id);
        if (message !== null && settle !== undefined) {
            pending.delete(message.id);
            settle(message.reply.kind === 'failed' ? err(message.reply.message) : ok(message.reply));
        }
    });
    worker.addEventListener('error', () => stop(UNAVAILABLE));
    const call: Call = async (request) => {
        if (!running) {
            return err(UNAVAILABLE);
        }
        if (!fitsMessage(request)) {
            return err('The request is too large for the owner module.');
        }
        nextId += 1;
        const message: RequestMessage = { id: nextId, request };
        const answer = new Promise<Result<WorkerReply, string>>((resolve) => pending.set(message.id, resolve));
        const timer = setTimeout(() => stop(TIMED_OUT), OWNER_CALL_TIMEOUT_MS);
        worker.postMessage(message);
        try {
            return await answer;
        } finally {
            clearTimeout(timer);
        }
    };
    return { call, stop };
}

function expect<K extends WorkerReply['kind'], T>(
    answer: Result<WorkerReply, string>,
    kind: K,
    read: (reply: Extract<WorkerReply, { kind: K }>) => T,
): Result<T, string> {
    if (!answer.ok) {
        return answer;
    }
    return answer.value.kind === kind ? ok(read(answer.value as Extract<WorkerReply, { kind: K }>)) : err(UNEXPECTED);
}

/**
 * Starts the owner worker, once for each unlock or new owner. `base` is where the cache's owner
 * routes are: empty self-hosted, `/orgs/{id}` in an organization.
 */
export function startOwnerWorker(base = ''): Result<OwnerWorker, string> {
    let worker: Worker;
    try {
        worker = new Worker(workerScript() as string, { type: 'module' });
    } catch {
        return err('The browser refused to start the owner module.');
    }
    const { call, stop } = caller(worker);

    return ok({
        unlock: async (cache, passphrase) =>
            expect(await call({ kind: 'unlock', cache, passphrase, base }), 'vault', (reply) => reply.facts),
        create: async (input) =>
            expect(await call({ kind: 'create', ...input, base, csrf: csrfToken() }), 'created', (reply) => ({
                facts: reply.facts,
                passphrase: reply.passphrase,
                problem: reply.problem,
            })),
        review: async (jwks, expected) =>
            expect(await call({ kind: 'review', jwks, expected }), 'review', (reply) => reply.review),
        approve: async (jwks, chosen, expected) =>
            expect(
                await call({ kind: 'approve', jwks, chosen, expected, csrf: csrfToken() }),
                'approved',
                (reply) => reply.report,
            ),
        repin: async (pair) =>
            expect(await call({ kind: 'repin', pair, csrf: csrfToken() }), 'vault', (reply) => reply.facts),
        placeholder: async (tenant) =>
            expect(await call({ kind: 'placeholder', tenant }), 'placeholder', (reply) => reply.key),
        readCacheToml: async (text) =>
            expect(await call({ kind: 'readCacheToml', text }), 'pins', (reply) => reply.pins),
        lock: async () => {
            await call({ kind: 'lock' });
            stop(UNAVAILABLE);
        },
    });
}
