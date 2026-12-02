import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer, request, type Server } from 'node:https';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface, type Interface } from 'node:readline';
import { DatabaseSync } from 'node:sqlite';

const APP_DIR = path.resolve(import.meta.dirname, '../../..');
const SERVER_BINARY = path.join(APP_DIR, '../target/debug/oxabl-cache-server');
const WORLD_BINARY = path.join(APP_DIR, 'tests/browser/world/target/debug/oxabl-cache-app-browser-world');
const START_TIMEOUT_MS = 20_000;
/** The addresses `scripts/in-netns.sh` adds to the loopback: one for each worker. */
const FIRST_HOST = 10;
const LAST_HOST = 25;
/** The port of the provider's second origin, where its token endpoint is. */
const TOKEN_PORT = 8443;

/** The caches every world's tenant has, in the order the server lists them. */
export const CACHE_NAMES = ['Docs site', 'Monorepo main'] as const;

export type CacheName = (typeof CACHE_NAMES)[number];

export type NonceBehaviour = 'echo' | 'wrong';

/** What the fake identity provider of tests/e2e does and saw, through its world process. */
export interface IdentityProvider {
    readonly issuer: string;
    readonly name: string;
    /** The origin of the token endpoint: a second origin, as some real providers have. */
    readonly tokenOrigin: string;
    /**
     * Who the provider signs in next, with which nonce, for which client id (the tenant's default
     * one when it is left out).
     */
    readonly signInWith: (nonce: NonceBehaviour, subject?: string, clientId?: string) => Promise<void>;
    /** The query strings of the authorization requests the browser sent. */
    readonly authorizations: () => Promise<URLSearchParams[]>;
}

/** A real cache server built from the workspace, its tenant, and the identity provider. */
export interface World {
    readonly server: string;
    readonly tenant: string;
    /** The tenant's default audience, the client id of its sign-in when the world starts. */
    readonly defaultClientId: string;
    /** Sets the tenant's sign-in pair back to the default client id when a test changed it. */
    readonly restoreSignIn: () => Promise<void>;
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
    /** Sets a cache's quota in the server's metadata, as uploads and commits would. */
    readonly setUsage: (name: string, usage: { hard: number; live: number; pending: number }) => void;
    readonly stop: () => Promise<void>;
}

interface Ready {
    readonly issuer: string;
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

/** The discovery document with its token endpoint moved to the provider's second origin. */
function withTokenOnSecondOrigin(body: Buffer, name: string): Buffer {
    const document = JSON.parse(body.toString('utf8')) as Record<string, unknown>;
    const token = document['token_endpoint'];
    if (typeof token === 'string') {
        const moved = new URL(token);
        moved.port = String(TOKEN_PORT);
        if (moved.hostname !== name) {
            throw new Error(`a token endpoint on an unexpected host: ${token}`);
        }
        document['token_endpoint'] = moved.toString();
    }
    return Buffer.from(JSON.stringify(document));
}

/**
 * The provider's addresses for browsers and the cache server: TLS on 443 and on the second
 * origin's port, forwarding to the provider and adding the CORS header a real provider sends,
 * which the fake one of tests/e2e does not need for the CLI. The discovery document names the
 * second origin as the token endpoint's.
 */
async function startCorsFront(ready: Ready, name: string, address: string, listen: number): Promise<Server> {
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
                            const document = withTokenOnSecondOrigin(Buffer.concat(parts), name);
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
    await new Promise<void>((resolve) => front.listen(listen, address, resolve));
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
        headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
        body: body === undefined ? null : JSON.stringify(body),
    });
    const text = await response.text();
    if (!response.ok) {
        throw new Error(`${method} ${route} answered ${String(response.status)}: ${text}`);
    }
    return text === '' ? null : (JSON.parse(text) as unknown);
}

type Ask = (command: unknown) => Promise<unknown>;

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
    const fronts = [
        await startCorsFront(provider.ready, name, address, 443),
        await startCorsFront(provider.ready, name, address, TOKEN_PORT),
    ];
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
        const signInWith = async (nonce: NonceBehaviour, subject = 'ada', client = made.clientId): Promise<void> => {
            const command = { sign_in: { client_id: client, nonce, subject } };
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
        return {
            server: started.listening.public,
            tenant: made.tenant,
            defaultClientId: made.clientId,
            restoreSignIn: async () => {
                const current = (await call(started.listening.public, made.admin, 'GET', '/v1/tenant/sign-in')) as {
                    client_id: string;
                };
                if (current.client_id !== made.clientId) {
                    await setSignIn(started.listening, made.admin, issuer, made.clientId, provider.ask);
                }
            },
            grantTenantAdmin: async (subject) => {
                await call(started.listening.public, made.admin, 'PUT', '/v1/tenant/grants', {
                    principal: (await userOf(subject)).id,
                    cache: null,
                    scopes: ['tenant:admin'],
                });
            },
            caches: made.caches as World['caches'],
            idp: {
                issuer,
                name,
                tokenOrigin: `https://${name}:${String(TOKEN_PORT)}`,
                signInWith,
                authorizations: async () => {
                    const answer = (await provider.ask({ authorizations: true })) as { authorizations: string[] };
                    return answer.authorizations.map((query) => new URLSearchParams(query));
                },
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
                            'UPDATE caches SET hard_bytes = ?, live_bytes = ?, pending_bytes = ? WHERE display_name = ?',
                        )
                        .run(usage.hard, usage.live, usage.pending, cache);
                    if (changed.changes !== 1) {
                        throw new Error(`no cache named ${cache}`);
                    }
                } finally {
                    database.close();
                }
            },
            stop: stopAll,
        };
    } catch (error) {
        await stopAll();
        throw error;
    }
}
