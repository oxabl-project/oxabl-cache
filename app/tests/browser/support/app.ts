import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';

const APP_DIR = path.resolve(import.meta.dirname, '../../..');
const DEBUG = path.join(APP_DIR, 'target/debug');
const START_TIMEOUT_MS = 20_000;

export interface RunningApp {
    readonly origin: string;
    /** The app's SQLite database file, for a test that needs rows the pages cannot make quickly. */
    readonly database: string;
    /** What the app wrote to its log so far; the log mailer writes each mail there. */
    readonly log: () => string;
    /**
     * Runs one of the app's console commands, such as `usage:read`, with the app's environment and
     * database, and `env` on top.
     */
    readonly command: (args: readonly string[], env?: Readonly<Record<string, string>>) => string;
    readonly stop: () => Promise<void>;
}

export interface AppOptions {
    /** The hosted service (`HOSTED=true`), with its accounts. */
    readonly hosted?: boolean;
    readonly env?: Readonly<Record<string, string>>;
}

function freePort(): Promise<number> {
    return new Promise((resolve, reject) => {
        const probe = createServer();
        probe.once('error', reject);
        probe.listen(0, '127.0.0.1', () => {
            const address = probe.address();
            probe.close(() => (typeof address === 'object' && address !== null ? resolve(address.port) : reject()));
        });
    });
}

async function waitUntilUp(origin: string, server: ChildProcess): Promise<void> {
    const deadline = Date.now() + START_TIMEOUT_MS;
    while (Date.now() < deadline) {
        if (server.exitCode !== null) {
            throw new Error(`the app exited with code ${server.exitCode}`);
        }
        try {
            if ((await fetch(`${origin}/up`)).ok) {
                return;
            }
        } catch {
            // Not listening yet.
        }
        await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error('the app did not start in time');
}

/**
 * Starts the debug binary, built by `cargo build --bins`, on a free port with its own database,
 * as a client of `cacheServer`. The page's assets are those of `pnpm run build`.
 */
export async function startApp(cacheServer: string, options: AppOptions = {}): Promise<RunningApp> {
    const dir = mkdtempSync(path.join(tmpdir(), 'oxabl-app-'));
    const port = await freePort();
    const origin = `http://127.0.0.1:${port}`;
    const database = path.join(dir, 'app.sqlite');
    const env = {
        ...process.env,
        APP_KEY: `base64:${randomBytes(32).toString('base64')}`,
        APP_ENV: 'production',
        APP_DEBUG: 'false',
        APP_URL: origin,
        DB_CONNECTION: 'sqlite',
        DATABASE_URL: `sqlite://${database}?mode=rwc`,
        SESSION_DRIVER: 'database',
        SESSION_ENCRYPT: 'true',
        CACHE_SERVER_URL: cacheServer,
        // Every test signs in from this one address.
        SIGN_IN_ATTEMPTS_PER_MINUTE: '10000',
        SERVER_HOST: '127.0.0.1',
        SERVER_PORT: String(port),
        LOG_CHANNEL: 'stderr',
        LOG_LEVEL: 'info',
        MAIL_MAILER: 'log',
        QUEUE_CONNECTION: 'sync',
        HOSTED: options.hosted === true ? 'true' : 'false',
        // Every test signs up and logs in from this one address.
        ACCOUNT_ATTEMPTS_PER_MINUTE: '10000',
        ...options.env,
    };
    const run = { cwd: APP_DIR, env, encoding: 'utf8' } as const;

    execFileSync(path.join(DEBUG, 'oxabl-cache-app'), ['migrate', '--force'], run);

    const server = spawn(path.join(DEBUG, 'oxabl-cache-app'), [], {
        cwd: APP_DIR,
        env,
        stdio: ['ignore', 'inherit', 'pipe'],
    });
    const logged: string[] = [];
    server.stderr?.on('data', (chunk: Buffer) => {
        logged.push(chunk.toString('utf8'));
        process.stderr.write(chunk);
    });
    try {
        await waitUntilUp(origin, server);
    } catch (error) {
        server.kill('SIGTERM');
        rmSync(dir, { recursive: true, force: true });
        throw error;
    }

    return {
        origin,
        database,
        log: () => logged.join(''),
        command: (args, extra = {}) =>
            execFileSync(path.join(DEBUG, 'oxabl-cache-app'), [...args], { ...run, env: { ...env, ...extra } }),
        stop: async () => {
            const exited = new Promise((resolve) => server.once('exit', resolve));
            server.kill('SIGTERM');
            await exited;
            rmSync(dir, { recursive: true, force: true });
        },
    };
}
