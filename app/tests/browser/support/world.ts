import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createHash, randomBytes } from 'node:crypto';
import { createServer, request, type Server } from 'node:https';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface, type Interface } from 'node:readline';
import { DatabaseSync } from 'node:sqlite';

const APP_DIR = path.resolve(import.meta.dirname, '../../..');
const SERVER_BINARY = path.join(APP_DIR, '../target/debug/oxabl-cache-server');
const WORLD_BINARY = path.join(APP_DIR, '../target/debug/oxabl-cache-app-browser-world');
const START_TIMEOUT_MS = 20_000;
/** The addresses `scripts/in-netns.sh` adds to the loopback: one for each worker. */
const FIRST_HOST = 10;
const LAST_HOST = 25;

/** The caches every world's tenant has, in the order the server lists them. */
export const CACHE_NAMES = ['Docs site', 'Monorepo main'] as const;

export type CacheName = (typeof CACHE_NAMES)[number];

export type NonceBehaviour = 'echo' | 'wrong';

/** Which of the provider's issuers: the tenant's sign-in issuer, or a second one it may register. */
export type IssuerChoice = 'sign-in' | 'second';

/** What the fake identity provider of tests/e2e does and saw, through its world process. */
export interface IdentityProvider {
    readonly issuer: string;
    /** A second issuer of the provider, registered only after `registerSecondIssuer`. */
    readonly secondIssuer: string;
    readonly name: string;
    /**
     * The origin of the token endpoint: a second origin on port 443 (`token.<name>`), as some real
     * providers have.
     */
    readonly tokenOrigin: string;
    /**
     * Who the provider signs in next, with which nonce, for which client id (the tenant's default
     * one when it is left out), at which issuer (the sign-in issuer when it is left out).
     */
    readonly signInWith: (
        nonce: NonceBehaviour,
        subject?: string,
        clientId?: string,
        issuer?: IssuerChoice,
    ) => Promise<void>;
    /** The query strings of the authorization requests the browser sent to an issuer. */
    readonly authorizations: (issuer?: IssuerChoice) => Promise<URLSearchParams[]>;
    /** A third issuer, which needs one client per kind of app; it serves only after `useClients`. */
    readonly clientsIssuer: string;
    /** Makes the third issuer serve this client list, signing `subject` in at every client. */
    readonly useClients: (subject: string, clients: readonly ProviderClient[]) => Promise<void>;
    /** The third issuer's authorization, device and token requests, in order. */
    readonly clientRequests: () => Promise<readonly ClientRequest[]>;
    /**
     * A device sign-in at the third issuer, as `oxabl-cache login` runs it (PKCE S256, the secret only
     * in the token request): the ID token, or the provider's error.
     */
    readonly deviceSignIn: (clientId: string, secret: string | null) => Promise<{ id_token?: string; error?: string }>;
}

/** One client registration at the third issuer. */
export interface ProviderClient {
    readonly id: string;
    readonly code: boolean;
    readonly device: boolean;
    readonly secret?: string;
    /** The redirect addresses the code grant accepts, each a prefix; empty for any loopback address. */
    readonly redirects: readonly string[];
}

export interface ClientRequest {
    readonly endpoint: 'authorize' | 'device' | 'token';
    readonly client_id: string | null;
    readonly secret: boolean;
}

/** How a stored join request is changed behind the owner's back, as a lying server would. */
export type Tampering = 'forged-signature' | 'other-device';

/** A cache's roster as the server keeps it, checked against the cache's owner keys. */
export interface RosterFacts {
    readonly version: number;
    readonly members: readonly { readonly label: string; readonly role: string }[];
}

/** A real cache server built from the workspace, its tenant, and the identity provider. */
export interface World {
    readonly server: string;
    /**
     * An operator token with only the hosted service's scopes, as the hosted app holds it. The server also serves
     * `/admin/v1` on its public listener, to scoped tokens only.
     */
    readonly appOperatorToken: string;
    readonly tenant: string;
    /** The tenant's default audience, the client id of its sign-in when the world starts. */
    readonly defaultClientId: string;
    /**
     * Sets the tenant's sign-in pair back to the default issuer and client id when a test changed it,
     * and clears the flows' own client ids.
     */
    readonly restoreSignIn: () => Promise<void>;
    /** Registers the provider's second issuer for the tenant, once its token endpoint is known. */
    readonly registerSecondIssuer: () => Promise<void>;
    /** Gives a member tenant-wide `tenant:admin`; it holds it from its next sign-in. */
    readonly grantTenantAdmin: (subject: string) => Promise<void>;
    readonly caches: Readonly<Record<CacheName, string>>;
    readonly idp: IdentityProvider;
    /** A call to the server's `/v1` API with the tenant admin's token, which no member of the world holds. */
    readonly asAdmin: (method: string, route: string, body?: unknown) => Promise<unknown>;
    /** Grants scopes on a cache (`null` for every cache) to a member that has signed in, named by its provider subject. */
    readonly grant: (subject: string, cache: string | null, scopes: readonly string[]) => Promise<void>;
    /** Disables a member on the server, as a tenant admin would: its sessions stop working. */
    readonly disableMember: (subject: string) => Promise<void>;
    /** A new cache with no roster, so a test can make its first owner. Returns its id. */
    readonly newCache: (name: string) => Promise<string>;
    /** Sets the tenant's sign-in pair to the provider's issuer and `clientId`, with a proof. */
    readonly setClientId: (clientId: string) => Promise<void>;
    /**
     * A member's device asks to join `cache`, as `oxabl-cache join` does: the member signs in with
     * `clientId` (the tenant's current one by default), holds `read` on the cache, and files a
     * request whose ID token binds a new device. Returns the request's descriptor.
     */
    readonly fileJoinRequest: (subject: string, cache: string, clientId?: string) => Promise<string>;
    /** Changes the stored join request of `descriptor` in the server's metadata. */
    readonly tamperJoinRequest: (descriptor: string, how: Tampering, subject: string, cache: string) => Promise<void>;
    /**
     * Makes the first owner of `cache` with a vault of format version 1 (no pinned client id),
     * stored as the member's own vault under `passphrase`.
     */
    readonly seedVersion1Owner: (subject: string, cache: string, passphrase: string) => Promise<void>;
    /** Stores, as the member's vault for `cache`, an owner vault that belongs to another cache. */
    readonly storeVaultOfAnotherCache: (subject: string, cache: string, passphrase: string) => Promise<void>;
    /** Publishes a next roster that a stranger signed, with the stranger's key registered. */
    readonly swapRoster: (cache: string) => Promise<void>;
    /** The roster the server holds, checked against the cache's owner keys. */
    readonly roster: (cache: string) => Promise<RosterFacts>;
    /** The roster high-water mark and the client id of a sealed vault. */
    readonly openVault: (sealed: string, passphrase: string) => Promise<{ high_water: number; client_id: string }>;
    /** Sets a cache's own quota (`null`: it follows the tenant's) and its bytes in the server's metadata, as uploads and commits would. */
    readonly setUsage: (name: string, usage: { hard: number | null; live: number; pending: number }) => void;
    /** Sets the tenant's hard quota in bytes (`null`: none) as the operator does, keeping its other limits. */
    readonly setTenantQuota: (hard: number | null) => Promise<void>;
    /** `GET /v1/auth/login-config` for a tenant, as `oxabl-cache login` reads it before it has a session. */
    readonly loginConfig: (tenant: string) => Promise<Record<string, unknown>>;
    /** `POST /v1/auth/oidc` for a tenant: the status, as `oxabl-cache login` gets it. */
    readonly exchange: (tenant: string, idToken: string) => Promise<number>;
    /** Every tenant's name and status, read on the operator listener. */
    readonly tenants: () => Promise<readonly { name: string; status: string; hard_bytes: number | null }[]>;
    /** A new tenant named `name`, made on the operator listener with the server's defaults. Returns its id. */
    readonly newTenant: (name: string) => Promise<string>;
    readonly stop: () => Promise<void>;
}

interface Ready {
    readonly issuer: string;
    readonly second_issuer: string;
    readonly clients_issuer: string;
    readonly token_name: string;
    readonly dns: string;
    readonly idp: string;
    readonly ca_file: string;
    readonly certificate_file: string;
    readonly key_file: string;
}

/** Reads one JSON line at a time from a process's stdout. */
class Lines {
    private readonly waiting: ((line: string) => void)[] = [];
    private readonly queued: string[] = [];

    constructor(reader: Interface) {
        reader.on('line', (line) => {
            const next = this.waiting.shift();
            if (next === undefined) {
                this.queued.push(line);
            } else {
                next(line);
            }
        });
    }

    async next(what: string): Promise<unknown> {
        const line =
            this.queued.shift() ??
            (await new Promise<string>((resolve, reject) => {
                const timer = setTimeout(() => reject(new Error(`no ${what} in time`)), START_TIMEOUT_MS);
                this.waiting.push((text) => {
                    clearTimeout(timer);
                    resolve(text);
                });
            }));
        return JSON.parse(line) as unknown;
    }
}

function exited(process: ChildProcess): Promise<void> {
    return process.exitCode !== null
        ? Promise.resolve()
        : new Promise((resolve) => process.once('exit', () => resolve()));
}

/** Starts the identity provider's world: the provider, its authority and its DNS server. */
async function startProvider(dir: string, name: string, address: string) {
    const world = spawn(WORLD_BINARY, [dir, name, address], { stdio: ['pipe', 'pipe', 'inherit'] });
    const lines = new Lines(createInterface({ input: world.stdout }));
    const ready = ((await lines.next('ready line from the identity provider')) as { ready: Ready }).ready;
    let queue = Promise.resolve<unknown>(undefined);
    const ask = (command: unknown): Promise<unknown> => {
        const answer = queue.then(async () => {
            world.stdin.write(`${JSON.stringify(command)}\n`);
            return lines.next('answer from the identity provider');
        });
        queue = answer.catch(() => undefined);
        return answer;
    };
    return { world, ready, ask };
}

/** Posts a form to the provider directly, as a CLI does: no browser, no CORS front. */
function postToProvider(ready: Ready, name: string, route: string, form: Record<string, string>): Promise<unknown> {
    const [host, port] = ready.idp.split(':');
    const body = new URLSearchParams(form).toString();
    return new Promise((resolve, reject) => {
        const sent = request(
            {
                host,
                port: Number(port),
                servername: name,
                ca: readFileSync(ready.ca_file),
                method: 'POST',
                path: route,
                headers: {
                    host: name,
                    'content-type': 'application/x-www-form-urlencoded',
                    'content-length': String(Buffer.byteLength(body)),
                },
            },
            (answer) => {
                const parts: Buffer[] = [];
                answer.on('data', (chunk: Buffer) => parts.push(chunk));
                answer.on('end', () => resolve(JSON.parse(Buffer.concat(parts).toString('utf8')) as unknown));
            },
        );
        sent.on('error', reject);
        sent.end(body);
    });
}

/** The device grant at the third issuer, approved at once by the fake provider. */
async function deviceSignIn(ready: Ready, name: string, clientId: string, secret: string | null) {
    const prefix = new URL(ready.clients_issuer).pathname;
    const verifier = randomBytes(32).toString('base64url');
    const challenge = createHash('sha256').update(verifier).digest('base64url');
    const started = (await postToProvider(ready, name, `${prefix}/device`, {
        client_id: clientId,
        scope: 'openid profile email',
        code_challenge: challenge,
        code_challenge_method: 'S256',
    })) as { device_code?: string; error?: string };
    if (started.device_code === undefined) {
        return { error: started.error ?? 'no device code' };
    }
    const form: Record<string, string> = {
        grant_type: 'urn:ietf:params:oauth:grant-type:device_code',
        device_code: started.device_code,
        client_id: clientId,
        code_verifier: verifier,
    };
    if (secret !== null) {
        form['client_secret'] = secret;
    }
    return (await postToProvider(ready, name, `${prefix}/token`, form)) as { id_token?: string; error?: string };
}

/** The discovery document with its token endpoint moved to the provider's second origin. */
function withTokenOnSecondOrigin(body: Buffer, name: string, tokenName: string): Buffer {
    const document = JSON.parse(body.toString('utf8')) as Record<string, unknown>;
    const token = document['token_endpoint'];
    if (typeof token === 'string') {
        const moved = new URL(token);
        if (moved.hostname !== name) {
            throw new Error(`a token endpoint on an unexpected host: ${token}`);
        }
        moved.hostname = tokenName;
        document['token_endpoint'] = moved.toString();
    }
    return Buffer.from(JSON.stringify(document));
}

/**
 * The provider's address for browsers and the cache server: TLS on 443 for its name and for its
 * second origin's name, forwarding to the provider and adding the CORS header a real provider
 * sends, which the fake one of tests/e2e does not need for the CLI. The discovery document names
 * the second origin as the token endpoint's.
 */
async function startCorsFront(ready: Ready, name: string, address: string): Promise<Server> {
    const [host, port] = ready.idp.split(':');
    const ca = readFileSync(ready.ca_file);
    const front = createServer(
        { cert: readFileSync(ready.certificate_file), key: readFileSync(ready.key_file) },
        (incoming, outgoing) => {
            const chunks: Buffer[] = [];
            incoming.on('data', (chunk: Buffer) => chunks.push(chunk));
            incoming.on('end', () => {
                const body = Buffer.concat(chunks);
                const headers: Record<string, string> = { host: name, 'content-length': String(body.length) };
                const contentType = incoming.headers['content-type'];
                if (contentType !== undefined) {
                    headers['content-type'] = contentType;
                }
                const upstream = request(
                    {
                        host,
                        port: Number(port),
                        servername: name,
                        ca,
                        method: incoming.method,
                        path: incoming.url,
                        headers,
                    },
                    (answer) => {
                        const status = answer.statusCode ?? 502;
                        const cors = { ...answer.headers, 'access-control-allow-origin': '*' };
                        if (!(incoming.url ?? '').endsWith('/.well-known/openid-configuration') || status !== 200) {
                            outgoing.writeHead(status, cors);
                            answer.pipe(outgoing);
                            return;
                        }
                        const parts: Buffer[] = [];
                        answer.on('data', (chunk: Buffer) => parts.push(chunk));
                        answer.on('end', () => {
                            const document = withTokenOnSecondOrigin(Buffer.concat(parts), name, ready.token_name);
                            outgoing.writeHead(status, { ...cors, 'content-length': String(document.length) });
                            outgoing.end(document);
                        });
                    },
                );
                upstream.on('error', () => outgoing.writeHead(502).end());
                upstream.end(body);
            });
        },
    );
    await new Promise<void>((resolve) => front.listen(443, address, resolve));
    return front;
}

interface Listening {
    readonly public: string;
    readonly admin: string;
}

/** Starts `oxabl-cache-server` from the workspace on a fresh directory; returns its addresses and operator token. */
async function startServer(dir: string, ready: Ready) {
    const config = path.join(dir, 'server.toml');
    writeFileSync(
        config,
        [
            '[server]',
            'listen = "127.0.0.1:0"',
            'admin_listen = "127.0.0.1:0"',
            'metrics_listen = "127.0.0.1:0"',
            'admin_on_public = true',
            '[metadata]',
            `url = "sqlite://${dir}/meta.db"`,
            '[store]',
            'kind = "fs"',
            `root = "${dir}/objects"`,
            '[keys]',
            `url_key_file = "${dir}/url.key"`,
            `claim_hash_key_file = "${dir}/claim.key"`,
            '[oidc]',
            'allowed_private_ranges = ["10.99.0.0/24"]',
            `dns_servers = ["${ready.dns}"]`,
            `extra_ca_file = "${ready.ca_file}"`,
            '',
        ].join('\n'),
    );
    const operator = execFileSync(SERVER_BINARY, ['-c', config, 'init'], { encoding: 'utf8' }).trim();
    const server = spawn(SERVER_BINARY, ['-c', config, 'serve'], { stdio: ['ignore', 'pipe', 'inherit'] });
    const lines = new Lines(createInterface({ input: server.stdout }));
    for (;;) {
        const line = (await lines.next('ready line from the cache server')) as { ready?: Record<string, string> };
        if (line.ready !== undefined) {
            const listening: Listening = {
                public: `http://${line.ready['listen'] ?? ''}`,
                admin: `http://${line.ready['admin_listen'] ?? ''}`,
            };
            return { server, operator, listening };
        }
    }
}

async function call(origin: string, token: string, method: string, route: string, body?: unknown): Promise<unknown> {
    const response = await fetch(`${origin}${route}`, {
        method,
        headers: {
            ...(token === '' ? {} : { authorization: `Bearer ${token}` }),
            'content-type': 'application/json',
        },
        body: body === undefined ? null : JSON.stringify(body),
    });
    const text = await response.text();
    if (!response.ok) {
        throw new Error(`${method} ${route} answered ${String(response.status)}: ${text}`);
    }
    return text === '' ? null : (JSON.parse(text) as unknown);
}

type Ask = (command: unknown) => Promise<unknown>;

const BINARY = 'application/vnd.oxabl-cache.v1';

/** Asks the world process and fails on its error answer. */
async function askFor<T>(ask: Ask, command: unknown): Promise<T> {
    const answer = (await ask(command)) as { error?: string };
    if (answer.error !== undefined) {
        throw new Error(`the world refused ${JSON.stringify(command).slice(0, 80)}: ${answer.error}`);
    }
    return answer as T;
}

async function getRoster(origin: string, token: string, cache: string): Promise<{ version: number; bytes: Buffer }> {
    const response = await fetch(`${origin}/v1/caches/${cache}/roster`, {
        headers: { authorization: `Bearer ${token}`, accept: BINARY },
    });
    if (!response.ok) {
        throw new Error(`GET roster answered ${String(response.status)}`);
    }
    const version = Number(/^"v(\d+)"$/u.exec(response.headers.get('etag') ?? '')?.[1]);
    return { version, bytes: Buffer.from(await response.arrayBuffer()) };
}

async function putRoster(origin: string, token: string, cache: string, current: number, roster: Buffer) {
    const response = await fetch(`${origin}/v1/caches/${cache}/roster`, {
        method: 'PUT',
        headers: { authorization: `Bearer ${token}`, 'content-type': BINARY, 'if-match': `"v${String(current)}"` },
        body: new Uint8Array(roster),
    });
    if (!response.ok) {
        throw new Error(`PUT roster answered ${String(response.status)}: ${await response.text()}`);
    }
}

/** `PUT /v1/tenant/sign-in` with a fresh proof of the pair from the provider. */
async function setSignIn(listening: Listening, admin: string, issuer: string, clientId: string, ask: Ask) {
    const proof = (await ask({ proof: { client_id: clientId } })) as { id_token?: string };
    if (proof.id_token === undefined) {
        throw new Error(`the identity provider made no proof: ${JSON.stringify(proof)}`);
    }
    await call(listening.public, admin, 'PUT', '/v1/tenant/sign-in', {
        issuer,
        client_id: clientId,
        id_token: proof.id_token,
    });
}

/** A tenant whose members sign in through the provider and read both caches by an access policy. */
async function makeTenant(listening: Listening, operator: string, issuer: string, ask: Ask) {
    const created = (await call(listening.admin, operator, 'POST', '/admin/v1/tenants', { name: 'acme' })) as {
        id: string;
    };
    const tenant = created.id;
    const admin = (
        (await call(listening.admin, operator, 'POST', `/admin/v1/tenants/${tenant}/tokens`, { name: 'admin' })) as {
            token: string;
        }
    ).token;
    const caches: Record<string, string> = {};
    for (const name of CACHE_NAMES) {
        const cache = (await call(listening.public, admin, 'POST', '/v1/tenant/caches', {
            display_name: name,
            owner_keys: ['07'.repeat(32)],
        })) as { id: string };
        caches[name] = cache.id;
    }
    // The provider names its token endpoint only once it has a code grant, and the server keeps
    // the discovery document it reads first for an hour: set the grant up before the server reads it.
    const grant = (await ask({ sign_in: { client_id: `oxabl-cache:${tenant}`, nonce: 'echo', subject: 'ada' } })) as {
        ok?: boolean;
    };
    if (grant.ok !== true) {
        throw new Error(`the identity provider refused the sign-in set-up: ${JSON.stringify(grant)}`);
    }
    await call(listening.public, admin, 'POST', '/v1/tenant/oidc/issuers', {
        issuer,
        shape: 'custom',
        id_claims: ['sub'],
    });
    await setSignIn(listening, admin, issuer, `oxabl-cache:${tenant}`, ask);
    await call(listening.public, admin, 'POST', '/v1/tenant/access-policies', {
        name: 'readers',
        issuer,
        claim: 'groups',
        value: '/oxabl-readers',
        grants: Object.values(caches).map((cache) => ({ cache, scopes: ['read'] })),
    });
    const config = (await call(listening.public, admin, 'GET', `/v1/auth/login-config?tenant=${tenant}`)) as {
        client_id: string;
    };
    return { tenant, admin, caches, clientId: config.client_id };
}

/**
 * Starts a world for the worker with this parallel index. Each worker has its own provider name
 * and address, so the browser of one worker never reaches another worker's provider.
 */
export async function startWorld(parallelIndex: number): Promise<World> {
    const host = FIRST_HOST + parallelIndex;
    if (host > LAST_HOST) {
        throw new Error(`at most ${String(LAST_HOST - FIRST_HOST + 1)} workers have an address of their own`);
    }
    const address = `10.99.0.${String(host)}`;
    const name = `idp-${String(parallelIndex)}.test`;
    const dir = mkdtempSync(path.join(tmpdir(), 'oxabl-world-'));
    const provider = await startProvider(dir, name, address);
    const fronts = [await startCorsFront(provider.ready, name, address)];
    const started = await startServer(dir, provider.ready);
    const stopAll = async (): Promise<void> => {
        started.server.kill('SIGTERM');
        provider.world.stdin.end();
        for (const front of fronts) {
            front.close();
        }
        await Promise.all([exited(started.server), exited(provider.world)]);
        rmSync(dir, { recursive: true, force: true });
    };
    try {
        const issuer = provider.ready.issuer;
        const made = await makeTenant(started.listening, started.operator, issuer, provider.ask);
        const appOperator = (await call(
            started.listening.admin,
            started.operator,
            'POST',
            '/admin/v1/operator-tokens',
            {
                name: 'app',
                scopes: ['tenants:read', 'tenants:write', 'tenants:delete', 'usage', 'health'],
            },
        )) as { token: string };
        const signInWith = async (
            nonce: NonceBehaviour,
            subject = 'ada',
            client = made.clientId,
            choice: IssuerChoice = 'sign-in',
        ): Promise<void> => {
            const command = { sign_in: { client_id: client, nonce, subject, issuer: choice } };
            const answer = (await provider.ask(command)) as { ok?: boolean };
            if (answer.ok !== true) {
                throw new Error(`the identity provider refused the sign-in set-up: ${JSON.stringify(answer)}`);
            }
        };
        const userOf = async (subject: string): Promise<{ id: string; subject: string }> => {
            const listed = (await call(started.listening.public, made.admin, 'GET', '/v1/tenant/users')) as {
                users: { id: string; subject: string }[];
            };
            const user = listed.users.find((candidate) => candidate.subject === subject);
            if (user === undefined) {
                throw new Error(`no member ${subject}`);
            }
            return user;
        };
        await signInWith('echo');
        const metadata = path.join(dir, 'meta.db');
        const server = started.listening.public;
        const currentClientId = async (): Promise<string> =>
            ((await call(server, made.admin, 'GET', '/v1/tenant/sign-in')) as { client_id: string }).client_id;
        const memberToken = async (subject: string, clientId: string, nonce?: string, signer = 'issuer') =>
            (
                await askFor<{ id_token: string }>(provider.ask, {
                    member_token: { client_id: clientId, subject, nonce, signer },
                })
            ).id_token;
        const sessionOf = async (subject: string, clientId: string): Promise<string> => {
            const idToken = await memberToken(subject, clientId);
            const session = (await call(server, '', 'POST', '/v1/auth/oidc', {
                tenant: made.tenant,
                id_token: idToken,
            })) as { token: string };
            return session.token;
        };
        /** A session of `subject` that holds `scopes` on `cache`, granted by the tenant admin. */
        const grantedSession = async (subject: string, cache: string, scopes: string[]): Promise<string> => {
            const audience = await currentClientId();
            await sessionOf(subject, audience);
            await call(server, made.admin, 'PUT', '/v1/tenant/grants', {
                principal: (await userOf(subject)).id,
                cache,
                scopes,
            });
            return sessionOf(subject, audience);
        };
        const ownerKeys = async (cache: string): Promise<string[]> =>
            (
                (await call(server, made.admin, 'GET', `/v1/tenant/caches/${cache}/owner-keys`)) as {
                    owner_keys: string[];
                }
            ).owner_keys;
        const updateJoinRequest = (column: 'id_token' | 'descriptor', value: string, descriptor: string): void => {
            const database = new DatabaseSync(metadata);
            try {
                database.exec('PRAGMA busy_timeout = 5000');
                const changed = database
                    .prepare(`UPDATE join_requests SET ${column} = ? WHERE descriptor = ?`)
                    .run(value, descriptor);
                if (changed.changes !== 1) {
                    throw new Error(`no join request for ${descriptor}`);
                }
            } finally {
                database.close();
            }
        };
        return {
            server: started.listening.public,
            appOperatorToken: appOperator.token,
            tenant: made.tenant,
            defaultClientId: made.clientId,
            restoreSignIn: async () => {
                const current = (await call(started.listening.public, made.admin, 'GET', '/v1/tenant/sign-in')) as {
                    issuer: string;
                    client_id: string;
                    clients?: Record<'device' | 'loopback', { client_id: string }>;
                };
                if (current.issuer !== issuer || current.client_id !== made.clientId) {
                    await setSignIn(started.listening, made.admin, issuer, made.clientId, provider.ask);
                }
                for (const flow of ['device', 'loopback'] as const) {
                    const own = current.clients?.[flow].client_id;
                    if (own !== undefined && own !== current.client_id) {
                        await call(server, made.admin, 'DELETE', `/v1/tenant/sign-in/clients/${flow}`);
                    }
                }
            },
            registerSecondIssuer: async () => {
                // As for the sign-in issuer: the grant first, so the discovery document the server
                // reads and keeps names the token endpoint.
                await signInWith('echo', 'ada', made.clientId, 'second');
                await call(server, made.admin, 'POST', '/v1/tenant/oidc/issuers', {
                    issuer: provider.ready.second_issuer,
                    shape: 'custom',
                    id_claims: ['sub'],
                });
            },
            grantTenantAdmin: async (subject) => {
                await call(started.listening.public, made.admin, 'PUT', '/v1/tenant/grants', {
                    principal: (await userOf(subject)).id,
                    cache: null,
                    scopes: ['tenant:admin'],
                });
            },
            caches: made.caches as World['caches'],
            newCache: async (name) =>
                (
                    (await call(server, made.admin, 'POST', '/v1/tenant/caches', {
                        display_name: name,
                        owner_keys: ['07'.repeat(32)],
                    })) as { id: string }
                ).id,
            setClientId: async (clientId) => setSignIn(started.listening, made.admin, issuer, clientId, provider.ask),
            fileJoinRequest: async (subject, cache, clientId) => {
                const audience = clientId ?? (await currentClientId());
                const session = await grantedSession(subject, cache, ['read']);
                const device = await askFor<{ descriptor: string; nonce: string }>(provider.ask, { device: { cache } });
                await call(server, session, 'POST', `/v1/caches/${cache}/join-requests`, {
                    descriptor: device.descriptor,
                    id_token: await memberToken(subject, audience, device.nonce),
                });
                return device.descriptor;
            },
            tamperJoinRequest: async (descriptor, how, subject, cache) => {
                if (how === 'other-device') {
                    const other = await askFor<{ descriptor: string }>(provider.ask, { device: { cache } });
                    updateJoinRequest('descriptor', other.descriptor, descriptor);
                    return;
                }
                // The same claims as the filed request, but a stranger's key signed them.
                const { nonce } = await askFor<{ nonce: string }>(provider.ask, { join_nonce: { cache, descriptor } });
                const forged = await memberToken(subject, await currentClientId(), nonce, 'stranger');
                updateJoinRequest('id_token', forged, descriptor);
            },
            seedVersion1Owner: async (subject, cache, passphrase) => {
                const owner = await askFor<{ vault: string; roster: string; signing_key: string }>(provider.ask, {
                    version_1_owner: { tenant: made.tenant, cache, issuer, label: subject, passphrase },
                });
                await call(server, made.admin, 'PUT', `/v1/tenant/caches/${cache}/owner-keys`, {
                    owner_keys: [...(await ownerKeys(cache)), owner.signing_key],
                });
                const session = await grantedSession(subject, cache, ['read', 'cache:admin']);
                await putRoster(server, session, cache, 0, Buffer.from(owner.roster, 'base64'));
                await call(server, session, 'PUT', `/v1/caches/${cache}/vault`, { version: 1, vault: owner.vault });
            },
            storeVaultOfAnotherCache: async (subject, cache, passphrase) => {
                const other = (
                    (await call(server, made.admin, 'POST', '/v1/tenant/caches', {
                        display_name: `Other of ${cache}`,
                        owner_keys: ['07'.repeat(32)],
                    })) as { id: string }
                ).id;
                const owner = await askFor<{ vault: string }>(provider.ask, {
                    version_1_owner: { tenant: made.tenant, cache: other, issuer, label: subject, passphrase },
                });
                const session = await sessionOf(subject, await currentClientId());
                await call(server, session, 'PUT', `/v1/caches/${cache}/vault`, { version: 1, vault: owner.vault });
            },
            swapRoster: async (cache) => {
                const reader = await grantedSession(`reader-${cache}`, cache, ['read']);
                const current = await getRoster(server, reader, cache);
                const keys = await ownerKeys(cache);
                const swapped = await askFor<{ roster: string; key: string }>(provider.ask, {
                    stranger_roster: { cache, roster: current.bytes.toString('base64'), owner_keys: keys },
                });
                await call(server, made.admin, 'PUT', `/v1/tenant/caches/${cache}/owner-keys`, {
                    owner_keys: [...keys, swapped.key],
                });
                const stranger = await grantedSession(`stranger-${cache}`, cache, ['read', 'cache:admin']);
                await putRoster(server, stranger, cache, current.version, Buffer.from(swapped.roster, 'base64'));
            },
            roster: async (cache) => {
                const reader = await grantedSession(`reader-${cache}`, cache, ['read']);
                const current = await getRoster(server, reader, cache);
                return askFor<RosterFacts>(provider.ask, {
                    describe_roster: {
                        cache,
                        roster: current.bytes.toString('base64'),
                        owner_keys: await ownerKeys(cache),
                    },
                });
            },
            openVault: async (sealed, passphrase) =>
                askFor<{ high_water: number; client_id: string }>(provider.ask, {
                    high_water: { vault: sealed, passphrase },
                }),
            idp: {
                issuer,
                secondIssuer: provider.ready.second_issuer,
                name,
                tokenOrigin: `https://${provider.ready.token_name}`,
                signInWith,
                authorizations: async (choice: IssuerChoice = 'sign-in') => {
                    const answer = (await provider.ask({ authorizations: choice === 'second' ? 'second' : true })) as {
                        authorizations: string[];
                    };
                    return answer.authorizations.map((query) => new URLSearchParams(query));
                },
                clientsIssuer: provider.ready.clients_issuer,
                useClients: async (subject, clients) => {
                    await askFor<{ ok: boolean }>(provider.ask, { clients: { subject, clients } });
                },
                clientRequests: async () =>
                    (await askFor<{ client_requests: ClientRequest[] }>(provider.ask, { client_requests: true }))
                        .client_requests,
                deviceSignIn: async (clientId, secret) => deviceSignIn(provider.ready, name, clientId, secret),
            },
            asAdmin: async (method, route, body) => call(started.listening.public, made.admin, method, route, body),
            grant: async (subject, cache, scopes) => {
                const user = await userOf(subject);
                await call(started.listening.public, made.admin, 'PUT', '/v1/tenant/grants', {
                    principal: user.id,
                    cache,
                    scopes,
                });
            },
            disableMember: async (subject) => {
                await call(
                    started.listening.public,
                    made.admin,
                    'DELETE',
                    `/v1/tenant/users/${(await userOf(subject)).id}`,
                );
            },
            setUsage: (cache, usage) => {
                const database = new DatabaseSync(metadata);
                try {
                    database.exec('PRAGMA busy_timeout = 5000');
                    const changed = database
                        .prepare(
                            'UPDATE caches SET own_hard_bytes = ?, live_bytes = ?, pending_bytes = ? WHERE display_name = ?',
                        )
                        .run(usage.hard, usage.live, usage.pending, cache);
                    if (changed.changes !== 1) {
                        throw new Error(`no cache named ${cache}`);
                    }
                } finally {
                    database.close();
                }
            },
            setTenantQuota: async (hard) => {
                const path = `/admin/v1/tenants/${made.tenant}`;
                const current = (await call(started.listening.admin, started.operator, 'GET', path)) as {
                    egress_bytes: number | null;
                    rate: number;
                    burst: number;
                };
                await call(started.listening.admin, started.operator, 'PUT', `${path}/quota`, {
                    hard_bytes: hard,
                    egress_bytes: current.egress_bytes,
                    rate: current.rate,
                    burst: current.burst,
                });
            },
            loginConfig: async (tenant) =>
                (await call(server, '', 'GET', `/v1/auth/login-config?tenant=${tenant}`)) as Record<string, unknown>,
            exchange: async (tenant, idToken) => {
                const response = await fetch(`${server}/v1/auth/oidc`, {
                    method: 'POST',
                    headers: { 'content-type': 'application/json' },
                    body: JSON.stringify({ tenant, id_token: idToken }),
                });
                await response.text();
                return response.status;
            },
            tenants: async () =>
                (
                    (await call(started.listening.admin, started.operator, 'GET', '/admin/v1/tenants')) as {
                        tenants: { name: string; status: string; hard_bytes: number | null }[];
                    }
                ).tenants,
            newTenant: async (name) =>
                (
                    (await call(started.listening.admin, started.operator, 'POST', '/admin/v1/tenants', { name })) as {
                        id: string;
                    }
                ).id,
            stop: stopAll,
        };
    } catch (error) {
        await stopAll();
        throw error;
    }
}
