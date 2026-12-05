import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { DatabaseSync } from 'node:sqlite';
import { expect, type Page } from '@playwright/test';
import { verifiedAccount } from '../../browser/support/accounts';
import { startApp, type RunningApp } from '../../browser/support/app';
import { newOrganization } from '../../browser/support/organizations';
import { billingPlans, ensurePrices, note, redact } from './stripe';

const APP_DIR = path.resolve(import.meta.dirname, '../../..');
const SERVER_BINARY = path.join(APP_DIR, '../target/debug/oxabl-cache-server');
const START_TIMEOUT_MS = 60_000;

/** The events the docs tell a deployment to enable on its endpoint (`docs/hosted.md`, "Billing"). */
export const HANDLED = [
    'checkout.session.completed',
    'customer.subscription.created',
    'customer.subscription.updated',
    'customer.subscription.deleted',
    'invoice.paid',
    'invoice.payment_failed',
] as const;

/** What `stripe listen` forwarded: each event id with the app's status. */
export interface Forwarded {
    readonly id: string;
    readonly type: string;
    readonly status: number;
}

export interface Stack {
    readonly dir: string;
    readonly app: RunningApp;
    readonly prices: Readonly<Record<string, string>>;
    /** The webhook signing secret of `stripe listen`. Never printed. */
    readonly webhookSecret: string;
    /** The API version `stripe listen` says the events carry. */
    readonly listenVersion: string;
    readonly forwarded: () => readonly Forwarded[];
    /** A call to the cache server's operator API with the root operator token. */
    readonly operator: (method: string, route: string, body?: unknown) => Promise<unknown>;
    /** The app's database, for the few rows the harness reads or links by hand. */
    readonly db: DatabaseSync;
    /** A new verified account with a new organization, and a tenant linked to it. */
    readonly organizationWithTenant: (
        page: Page,
        name: string,
    ) => Promise<{ id: string; tenant: string; email: string }>;
    /** Runs `billing:enforce` with the app's clock at `at` (Unix seconds), through libfaketime. */
    readonly enforceAt: (at: number) => string;
    readonly stop: () => Promise<void>;
}

function lines(child: ChildProcess, stream: 'stdout' | 'stderr', each: (line: string) => void): void {
    const input = child[stream];
    if (input === null) {
        throw new Error(`no ${stream}`);
    }
    createInterface({ input }).on('line', each);
}

export function exited(child: ChildProcess): Promise<void> {
    return child.exitCode !== null || child.signalCode !== null
        ? Promise.resolve()
        : new Promise((resolve) => child.once('exit', () => resolve()));
}

export async function call(
    origin: string,
    token: string,
    method: string,
    route: string,
    body?: unknown,
): Promise<unknown> {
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

/** The cache server of the workspace with `admin_on_public`, as the browser world runs it. */
export async function startServer(dir: string) {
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
            '',
        ].join('\n'),
    );
    const operator = execFileSync(SERVER_BINARY, ['-c', config, 'init'], { encoding: 'utf8' }).trim();
    const server = spawn(SERVER_BINARY, ['-c', config, 'serve'], { stdio: ['ignore', 'pipe', 'inherit'] });
    const ready = await new Promise<Record<string, string>>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('the cache server did not start in time')), START_TIMEOUT_MS);
        lines(server, 'stdout', (line) => {
            const parsed = JSON.parse(line) as { ready?: Record<string, string> };
            if (parsed.ready !== undefined) {
                clearTimeout(timer);
                resolve(parsed.ready);
            }
        });
    });
    return {
        server,
        operator,
        publicUrl: `http://${ready['listen'] ?? ''}`,
        adminUrl: `http://${ready['admin_listen'] ?? ''}`,
    };
}

/** The Stripe CLI from `STRIPE_CLI` (run.sh sets it), with the key in its environment, not its arguments. */
function stripeCli(dir: string, args: readonly string[]) {
    const binary = process.env['STRIPE_CLI'] ?? 'stripe';
    const home = path.join(dir, 'stripe-cli');
    mkdirSync(home, { recursive: true });
    return {
        binary,
        args,
        env: {
            PATH: process.env['PATH'] ?? '',
            HOME: home,
            XDG_CONFIG_HOME: home,
            STRIPE_API_KEY: process.env['STRIPE_TEST_KEY'] ?? '',
            STRIPE_CLI_TELEMETRY_OPTOUT: '1',
        },
    };
}

/**
 * `stripe listen` forwarding the sandbox's events to the app's hook. Resolves once it says it is
 * ready, with the API version it names. Its output carries the signing secret, so it is read here
 * and never printed.
 */
async function startListen(dir: string, origin: string, forwarded: Forwarded[]) {
    const cli = stripeCli(dir, ['listen', '--events', HANDLED.join(','), '--forward-to', `${origin}/hooks/stripe`]);
    const listen = spawn(cli.binary, cli.args, { env: cli.env, stdio: ['ignore', 'pipe', 'pipe'] });
    const types = new Map<string, string>();
    const version = await new Promise<string>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('stripe listen was not ready in time')), START_TIMEOUT_MS);
        const each = (line: string) => {
            const ready = /Ready!.*API Version \[([^\]]+)\]/u.exec(line);
            if (ready !== null) {
                clearTimeout(timer);
                resolve(ready[1] ?? '');
            }
            const sent = /-->\s+(\S+)\s+\[(evt_\w+)\]/u.exec(line);
            if (sent !== null) {
                types.set(sent[2] ?? '', sent[1] ?? '');
            }
            const answered = /<--\s+\[(\d{3})\]\s+POST\s+\S+\s+\[(evt_\w+)\]/u.exec(line);
            if (answered !== null) {
                const id = answered[2] ?? '';
                forwarded.push({ id, type: types.get(id) ?? '', status: Number(answered[1]) });
            }
            if (/error/iu.test(line) && !/whsec_|-->|<--/u.test(line)) {
                note(`stripe listen: ${redact(line)}`);
            }
        };
        lines(listen, 'stdout', each);
        lines(listen, 'stderr', each);
        listen.once('exit', (code) => reject(new Error(`stripe listen exited with ${String(code)}`)));
    });
    return { listen, version };
}

export async function startStack(): Promise<Stack> {
    const scratch = process.env['STRIPE_LIVE_DIR'] ?? tmpdir();
    mkdirSync(scratch, { recursive: true });
    const dir = mkdtempSync(path.join(scratch, 'oxabl-stripe-live-'));
    let cacheServer: ChildProcess | undefined;
    let listen: ChildProcess | undefined;
    let app: RunningApp | undefined;
    let db: DatabaseSync | undefined;
    const stopAll = async () => {
        db?.close();
        if (listen !== undefined) {
            listen.kill('SIGTERM');
            await exited(listen);
        }
        await app?.stop();
        if (cacheServer !== undefined) {
            cacheServer.kill('SIGTERM');
            await exited(cacheServer);
        }
        rmSync(dir, { recursive: true, force: true });
    };
    try {
        const prices = await ensurePrices();
        const started = await startServer(dir);
        cacheServer = started.server;
        const appOperator = (
            (await call(started.adminUrl, started.operator, 'POST', '/admin/v1/operator-tokens', {
                name: 'app',
                scopes: ['tenants:read', 'tenants:write'],
            })) as { token: string }
        ).token;

        const secretCli = stripeCli(dir, ['listen', '--print-secret']);
        const webhookSecret = execFileSync(secretCli.binary, secretCli.args, {
            env: secretCli.env,
            encoding: 'utf8',
            stdio: ['ignore', 'pipe', 'ignore'],
        }).trim();
        if (!/^whsec_\w{20,}$/u.test(webhookSecret)) {
            throw new Error('stripe listen --print-secret gave no signing secret');
        }

        const database = path.join(dir, 'app.sqlite');
        app = await startApp(started.publicUrl, {
            hosted: true,
            env: {
                DATABASE_URL: `sqlite://${database}?mode=rwc`,
                OXABL_OPERATOR_TOKEN: appOperator,
                STRIPE_SECRET_KEY: process.env['STRIPE_TEST_KEY'] ?? '',
                STRIPE_WEBHOOK_SECRET: webhookSecret,
                BILLING_PLANS: billingPlans(prices),
            },
        });
        db = new DatabaseSync(database);
        db.exec('PRAGMA busy_timeout = 5000');

        const forwarded: Forwarded[] = [];
        const listening = await startListen(dir, app.origin, forwarded);
        listen = listening.listen;

        const running = app;
        const opened = db;
        const operator = (method: string, route: string, body?: unknown) =>
            call(started.adminUrl, started.operator, method, route, body);
        return {
            dir,
            app: running,
            prices,
            webhookSecret,
            listenVersion: listening.version,
            forwarded: () => forwarded,
            operator,
            db: opened,
            organizationWithTenant: async (page, name) => {
                const email = await verifiedAccount(page, running);
                const id = await newOrganization(page, running, name);
                // The wizard's tenant creation needs an identity provider; the browser suite covers
                // it. Here the operator makes the tenant under the organization's id, as the wizard
                // names it, and the harness links it.
                const tenant = ((await operator('POST', '/admin/v1/tenants', { name: id })) as { id: string }).id;
                const linked = opened
                    .prepare('UPDATE organizations SET tenant_id = ? WHERE public_id = ? AND tenant_id IS NULL')
                    .run(tenant, id);
                expect(linked.changes, 'the tenant is linked to the organization').toBe(1);
                return { id, tenant, email };
            },
            enforceAt: (at) =>
                running.command(['billing:enforce'], {
                    LD_PRELOAD: faketimeLibrary(),
                    FAKETIME: `@${new Date(at * 1000).toISOString().slice(0, 19).replace('T', ' ')}`,
                    FAKETIME_NO_CACHE: '1',
                    FAKETIME_DONT_FAKE_MONOTONIC: '1',
                    TZ: 'UTC',
                }),
            stop: stopAll,
        };
    } catch (error) {
        await stopAll();
        throw error;
    }
}

/** The multi-threaded libfaketime of the dev shell, next to `faketime` on `PATH`. */
function faketimeLibrary(): string {
    for (const dir of (process.env['PATH'] ?? '').split(path.delimiter)) {
        const binary = path.join(dir, 'faketime');
        if (existsSync(binary)) {
            const library = path.join(path.dirname(path.dirname(realpathSync(binary))), 'lib/libfaketimeMT.so.1');
            if (existsSync(library)) {
                return library;
            }
        }
    }
    throw new Error('libfaketime is not on PATH: run inside nix develop');
}
