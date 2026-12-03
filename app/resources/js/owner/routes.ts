// The owner worker's calls to the app's owner routes. The app relays each to the cache server with
// the member's session; the worker trusts none of the answers it checks itself.
import { objectOf, parseJson } from '../sign-in/decode';
import { err, ok, type Result } from '../sign-in/result';
import { base64Of, bytesOfBase64 } from './base64';
import { REQUEST_TIMEOUT_MS, RESPONSE_BYTES_MAX } from './limits';

export interface Failure {
    /** The app's status, or `null` when no answer came. */
    readonly status: number | null;
    readonly message: string;
}

export interface Stored {
    readonly version: number;
    readonly bytes: Uint8Array;
}

/** One pending request as the page may show it. */
export interface ListedRequest {
    readonly id: string;
    readonly label: string;
    readonly descriptor: string;
    readonly createdAt: number;
}

export interface JoinList {
    readonly requests: readonly ListedRequest[];
    /** The server's list as JSON text, ID tokens included, for the WebAssembly check only. */
    readonly forwarded: string;
}

type Answer<T> = Result<T, Failure>;

const NO_ANSWER: Failure = { status: null, message: 'The app did not answer.' };
const SESSION_ENDED = 'Your session ended. Reload the page and sign in again.';

function failureOf(status: number, body: Readonly<Record<string, unknown>> | null): Failure {
    if (status === 401) {
        return { status, message: SESSION_ENDED };
    }
    const said = body?.['message'];
    return { status, message: typeof said === 'string' ? said : `The app answered ${String(status)}.` };
}

async function call(
    path: string,
    method: string,
    body: unknown,
    csrf: string | null,
    headers: Record<string, string> = {},
): Promise<Answer<Readonly<Record<string, unknown>> | null>> {
    let response: Response;
    try {
        response = await fetch(new URL(path, self.location.origin), {
            method,
            headers: {
                accept: 'application/json',
                ...(body === undefined ? {} : { 'content-type': 'application/json' }),
                ...(csrf === null ? {} : { 'x-xsrf-token': csrf }),
                ...headers,
            },
            body: body === undefined ? null : JSON.stringify(body),
            cache: 'no-store',
            credentials: 'same-origin',
            redirect: 'error',
            signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
        });
    } catch {
        return err(NO_ANSWER);
    }
    let text: string;
    try {
        text = await response.text();
    } catch {
        return err(NO_ANSWER);
    }
    const parsed = text === '' || text.length > RESPONSE_BYTES_MAX ? null : objectOf(parseJson(text));
    return response.ok ? ok(parsed) : err(failureOf(response.status, parsed));
}

const UNEXPECTED: Failure = { status: null, message: "The app's answer is not what the owner module expected." };

function stored(body: Readonly<Record<string, unknown>> | null, field: string): Answer<Stored> {
    const version = body?.['version'];
    const encoded = body?.[field];
    const bytes = typeof encoded === 'string' ? bytesOfBase64(encoded) : null;
    return typeof version === 'number' && Number.isSafeInteger(version) && bytes !== null
        ? ok({ version, bytes })
        : err(UNEXPECTED);
}

export class OwnerRoutes {
    private readonly base: string;

    /** `place` is where the member's pages are: empty self-hosted, `/orgs/{id}` in an organization. */
    constructor(cache: string, place = '') {
        this.base = `${place}/caches/${encodeURIComponent(cache)}/owner`;
    }

    async vault(): Promise<Answer<Stored>> {
        const answer = await call(`${this.base}/vault`, 'GET', undefined, null);
        return answer.ok ? stored(answer.value, 'vault') : answer;
    }

    async putVault(next: Stored, csrf: string): Promise<Answer<null>> {
        const answer = await call(
            `${this.base}/vault`,
            'PUT',
            { version: next.version, vault: base64Of(next.bytes) },
            csrf,
        );
        return answer.ok ? ok(null) : answer;
    }

    async roster(): Promise<Answer<Stored>> {
        const answer = await call(`${this.base}/roster`, 'GET', undefined, null);
        return answer.ok ? stored(answer.value, 'roster') : answer;
    }

    /** Publishes `roster` over version `current`; a stale version answers 412. */
    async putRoster(current: number, roster: Uint8Array, csrf: string): Promise<Answer<null>> {
        const answer = await call(`${this.base}/roster`, 'PUT', { roster: base64Of(roster) }, csrf, {
            'if-match': `"v${String(current)}"`,
        });
        return answer.ok ? ok(null) : answer;
    }

    async joinRequests(): Promise<Answer<JoinList>> {
        const answer = await call(`${this.base}/join-requests`, 'GET', undefined, null);
        if (!answer.ok) {
            return answer;
        }
        const list = answer.value?.['requests'];
        if (!Array.isArray(list)) {
            return err(UNEXPECTED);
        }
        const requests: ListedRequest[] = [];
        for (const item of list) {
            const source = objectOf(item);
            const [id, label, descriptor, createdAt] = ['id', 'label', 'descriptor', 'created_at'].map(
                (name) => source?.[name],
            );
            if (
                typeof id !== 'string' ||
                typeof label !== 'string' ||
                typeof descriptor !== 'string' ||
                typeof createdAt !== 'number'
            ) {
                return err(UNEXPECTED);
            }
            requests.push({ id, label, descriptor, createdAt });
        }
        return ok({ requests, forwarded: JSON.stringify(list) });
    }

    async decide(id: string, state: 'approved' | 'rejected', csrf: string): Promise<Answer<null>> {
        const answer = await call(
            `${this.base}/join-requests/${encodeURIComponent(id)}/state`,
            'POST',
            { state },
            csrf,
        );
        return answer.ok ? ok(null) : answer;
    }

    async addOwnerKey(key: string, csrf: string): Promise<Answer<null>> {
        const answer = await call(`${this.base}/owner-keys`, 'POST', { key }, csrf);
        return answer.ok ? ok(null) : answer;
    }
}
