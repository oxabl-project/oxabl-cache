import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { startApp, type RunningApp } from '../../browser/support/app';
import type { Idp, IdpSetup } from './idp';

const APP_DIR = path.resolve(import.meta.dirname, '../../..');
export const REPO_TARGET = path.join(APP_DIR, '../target/debug');
const START_TIMEOUT_MS = 30_000;

/** The caches of the tenant, by name. */
export const CACHE_NAMES = ['Docs site', 'Monorepo main'] as const;

export interface Stack<I extends Idp> {
    readonly dir: string;
    readonly caFile: string;
    readonly idp: I;
    readonly serverUrl: string;
    readonly tenant: string;
    readonly adminToken: string;
    readonly caches: Readonly<Record<(typeof CACHE_NAMES)[number], string>>;
    readonly app: RunningApp;
    /**
     * Starts the hosted service against this server, with an operator token scoped to
     * `tenants:read` and `tenants:write`, as the service holds it. `stop` stops it too.
     */
    readonly startHostedApp: () => Promise<RunningApp>;
    /** The origin of the app: the registration's redirect address and web origin. */
    readonly appOrigin: string;
    /** A call to the cache server with the tenant admin's token. */
    readonly asAdmin: (method: string, route: string, body?: unknown) => Promise<unknown>;
    /** Sets the tenant's sign-in to the provider's issuer and client, proved by an ID token. */
    readonly setSignIn: (idToken: string) => Promise<void>;
    readonly stop: () => Promise<void>;
}

interface Ready {
    readonly dns: string;
    readonly ca_file: string;
    readonly certificate_file: string;
    readonly key_file: string;
}

function lineReader(child: ChildProcess) {
    const queued: string[] = [];
    const waiting: ((line: string) => void)[] = [];
    if (child.stdout === null) {
        throw new Error('no stdout');
    }
    createInterface({ input: child.stdout }).on('line', (line) => {
        const next = waiting.shift();
        if (next === undefined) {
            queued.push(line);
        } else {
            next(line);
        }
    });
    return (what: string): Promise<string> => {
        const line = queued.shift();
        if (line !== undefined) {
            return Promise.resolve(line);
        }
        return new Promise((resolve, reject) => {
            const timer = setTimeout(() => reject(new Error(`no ${what} in time`)), START_TIMEOUT_MS);
            waiting.push((text) => {
                clearTimeout(timer);
                resolve(text);
            });
        });
    };
}

async function call(origin: string, token: string, method: string, route: string, body?: unknown): Promise<unknown> {
    const response = await fetch(`${origin}${route}`, {
        method,
        headers: { ...(token === '' ? {} : { authorization: `Bearer ${token}` }), 'content-type': 'application/json' },
        body: body === undefined ? null : JSON.stringify(body),
    });
    const text = await response.text();
    if (!response.ok) {
        throw new Error(`${method} ${route} answered ${String(response.status)}: ${text}`);
    }
    return text === '' ? null : (JSON.parse(text) as unknown);
}

/** Starts the cache server of the workspace. It trusts the test authority and resolves names through the test DNS. */
async function startServer(dir: string, ready: Ready) {
    const config = path.join(dir, 'server.toml');
    const binary = path.join(REPO_TARGET, 'oxabl-cache-server');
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
            'allowed_private_ranges = ["127.0.0.0/8"]',
            `dns_servers = ["${ready.dns}"]`,
            `extra_ca_file = "${ready.ca_file}"`,
            '',
        ].join('\n'),
    );
    const operator = execFileSync(binary, ['-c', config, 'init'], { encoding: 'utf8' }).trim();
    const server = spawn(binary, ['-c', config, 'serve'], { stdio: ['ignore', 'pipe', 'inherit'] });
    const next = lineReader(server);
    for (;;) {
        const line = JSON.parse(await next('ready line from the cache server')) as { ready?: Record<string, string> };
        if (line.ready !== undefined) {
            return {
                server,
                operator,
                publicUrl: `http://${line.ready['listen'] ?? ''}`,
                adminUrl: `http://${line.ready['admin_listen'] ?? ''}`,
            };
        }
    }
}

function exited(process: ChildProcess): Promise<void> {
    return process.exitCode !== null
        ? Promise.resolve()
        : new Promise((resolve) => process.once('exit', () => resolve()));
}

/**
 * Starts everything the spike needs besides the browser: the test authority and its DNS (the
 * browser world's process, used for nothing else), the provider behind TLS, a cache server, a
 * tenant, and the app. The tenant has no sign-in yet: `setSignIn` sets it once an ID token exists.
 */
export async function startStack<I extends Idp>(setup: IdpSetup<I>): Promise<Stack<I>> {
    const scratch = process.env['IDP_SPIKE_DIR'] ?? tmpdir();
    mkdirSync(scratch, { recursive: true });
    const dir = mkdtempSync(path.join(scratch, 'oxabl-idp-spike-'));
    const certificates = path.join(dir, 'certs');
    mkdirSync(certificates);
    const world = spawn(
        path.join(REPO_TARGET, 'oxabl-cache-app-browser-world'),
        [certificates, setup.host, '127.0.0.1'],
        {
            stdio: ['pipe', 'pipe', 'inherit'],
        },
    );
    const stopWorld = async () => {
        world.stdin?.end();
        await exited(world);
    };
    let idp: I | undefined;
    let cacheServer: ChildProcess | undefined;
    let app: RunningApp | undefined;
    const hostedApps: RunningApp[] = [];
    const stopAll = async (): Promise<void> => {
        await app?.stop();
        for (const hosted of hostedApps) {
            await hosted.stop();
        }
        if (cacheServer !== undefined) {
            cacheServer.kill('SIGTERM');
            await exited(cacheServer);
        }
        idp?.stop();
        await stopWorld();
        rmSync(dir, { recursive: true, force: true });
    };
    try {
        const ready = (JSON.parse(await lineReader(world)('ready line from the browser world')) as { ready: Ready })
            .ready;
        // The container's user reads the key; the files live in this run's directory only.
        chmodSync(ready.key_file, 0o644);
        const started = await setup.start(ready.certificate_file, ready.key_file, readFileSync(ready.ca_file));
        idp = started;

        const server = await startServer(dir, ready);
        cacheServer = server.server;
        const created = (await call(server.adminUrl, server.operator, 'POST', '/admin/v1/tenants', {
            name: 'acme',
        })) as {
            id: string;
        };
        const tenant = created.id;
        const adminToken = (
            (await call(server.adminUrl, server.operator, 'POST', `/admin/v1/tenants/${tenant}/tokens`, {
                name: 'admin',
            })) as { token: string }
        ).token;
        const caches: Record<string, string> = {};
        for (const name of CACHE_NAMES) {
            const cache = (await call(server.publicUrl, adminToken, 'POST', '/v1/tenant/caches', {
                display_name: name,
                owner_keys: ['07'.repeat(32)],
            })) as { id: string };
            caches[name] = cache.id;
        }
        app = await startApp(server.publicUrl);
        const appOperator = (
            (await call(server.adminUrl, server.operator, 'POST', '/admin/v1/operator-tokens', {
                name: 'app',
                scopes: ['tenants:read', 'tenants:write'],
            })) as { token: string }
        ).token;
        const appOrigin = app.origin;
        const asAdmin = (method: string, route: string, body?: unknown) =>
            call(server.publicUrl, adminToken, method, route, body);

        return {
            dir,
            caFile: ready.ca_file,
            idp: started,
            serverUrl: server.publicUrl,
            tenant,
            adminToken,
            caches: caches as Stack<I>['caches'],
            app,
            startHostedApp: async () => {
                const hosted = await startApp(server.publicUrl, {
                    hosted: true,
                    env: { OXABL_OPERATOR_TOKEN: appOperator },
                });
                hostedApps.push(hosted);
                return hosted;
            },
            appOrigin,
            asAdmin,
            setSignIn: async (idToken) => {
                await asAdmin('PUT', '/v1/tenant/sign-in', {
                    issuer: setup.issuer,
                    client_id: setup.clientId(started),
                    id_token: idToken,
                });
            },
            stop: stopAll,
        };
    } catch (error) {
        await stopAll();
        throw error;
    }
}
