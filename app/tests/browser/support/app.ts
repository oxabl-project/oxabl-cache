import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';

const APP_DIR = path.resolve(import.meta.dirname, '../../..');
const DEBUG = path.join(APP_DIR, 'target/debug');
const START_TIMEOUT_MS = 20_000;

export interface Seeded {
    readonly admin: string;
    readonly reader: string;
    readonly cache: string;
}

export interface RunningApp {
    readonly origin: string;
    readonly seeded: Seeded;
    readonly stop: () => Promise<void>;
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
 * Starts the debug binary, built by `cargo build --bins --examples`, on a free port with its own
 * databases and one seeded tenant. The page's assets are those of `pnpm run build`.
 */
export async function startApp(): Promise<RunningApp> {
    const dir = mkdtempSync(path.join(tmpdir(), 'oxabl-app-'));
    const port = await freePort();
    const origin = `http://127.0.0.1:${port}`;
    const env = {
        ...process.env,
        APP_KEY: `base64:${randomBytes(32).toString('base64')}`,
        APP_ENV: 'production',
        APP_DEBUG: 'false',
        APP_URL: origin,
        DATABASE_URL: `sqlite://${path.join(dir, 'app.sqlite')}?mode=rwc`,
        OXABL_META_PATH: path.join(dir, 'meta.sqlite'),
        OXABL_STORE_DIR: path.join(dir, 'objects'),
        SERVER_HOST: '127.0.0.1',
        SERVER_PORT: String(port),
    };
    const run = { cwd: APP_DIR, env, encoding: 'utf8' } as const;

    execFileSync(path.join(DEBUG, 'oxabl-cache-app'), ['migrate', '--force'], run);
    const seeded = JSON.parse(execFileSync(path.join(DEBUG, 'examples/seed_tenant'), [], run)) as Seeded;

    const server = spawn(path.join(DEBUG, 'oxabl-cache-app'), [], { cwd: APP_DIR, env, stdio: 'inherit' });
    try {
        await waitUntilUp(origin, server);
    } catch (error) {
        server.kill('SIGTERM');
        rmSync(dir, { recursive: true, force: true });
        throw error;
    }

    return {
        origin,
        seeded,
        stop: async () => {
            const exited = new Promise((resolve) => server.once('exit', resolve));
            server.kill('SIGTERM');
            await exited;
            rmSync(dir, { recursive: true, force: true });
        },
    };
}
