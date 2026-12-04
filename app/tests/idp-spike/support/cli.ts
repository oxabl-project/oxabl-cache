import { execFileSync, spawn } from 'node:child_process';
import { chmodSync, mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { REPO_TARGET } from './stack';

export const BINARY = path.join(REPO_TARGET, 'oxabl-cache');

/** One person at a machine of their own: a home directory, an identity file and a repository. */
export interface Person {
    readonly dir: string;
    readonly repo: string;
    /** The global flags that make a command act as this person. */
    readonly flags: readonly string[];
    readonly writeCacheToml: (text: string) => void;
}

export function newPerson(parent: string, name: string, caFile: string): Person {
    const dir = path.join(parent, name);
    const repo = path.join(dir, 'repo');
    mkdirSync(path.join(repo, '.oxabl'), { recursive: true });
    const passphrase = path.join(dir, 'passphrase');
    writeFileSync(passphrase, `pass-${name}-${String(process.pid)}\n`);
    chmodSync(passphrase, 0o600);
    return {
        dir,
        repo,
        flags: [
            '--identity-file',
            path.join(dir, 'identity'),
            '--passphrase-file',
            passphrase,
            '--state-dir',
            path.join(dir, 'state'),
            '--repo',
            repo,
            '--ca-file',
            caFile,
        ],
        writeCacheToml: (text) => writeFileSync(path.join(repo, '.oxabl', 'cache.toml'), text),
    };
}

export function environment(person: Person): NodeJS.ProcessEnv {
    const env: NodeJS.ProcessEnv = {};
    for (const [name, value] of Object.entries(process.env)) {
        if (!name.startsWith('OXABL_CACHE_') && name !== 'CI') {
            env[name] = value;
        }
    }
    return {
        ...env,
        HOME: person.dir,
        XDG_CONFIG_HOME: path.join(person.dir, 'config'),
        XDG_STATE_HOME: path.join(person.dir, 'state'),
        DBUS_SESSION_BUS_ADDRESS: 'disabled:',
        // `join` runs this program with the sign-in address; the harness reads the address from stderr.
        BROWSER: 'true',
    };
}

/** Runs a command to its end and returns its stdout; throws with its stderr on a non-zero exit. */
export function run(person: Person, args: readonly string[], extra: readonly string[] = ['--json']): string {
    return execFileSync(BINARY, [...args, ...extra, ...person.flags], {
        env: environment(person),
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'pipe'],
    });
}

export interface Running {
    /** Resolves with the first stderr line that matches, after it was printed. */
    readonly stderrMatch: (pattern: RegExp) => Promise<RegExpMatchArray>;
    readonly done: Promise<{ code: number; stdout: string; stderr: string }>;
    readonly kill: () => void;
}

/** Starts a command that waits for a person, such as `login` and `join`. */
export function start(person: Person, args: readonly string[]): Running {
    const child = spawn(BINARY, [...args, '--json', ...person.flags], {
        env: environment(person),
        stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    const listeners: (() => void)[] = [];
    child.stdout.on('data', (chunk: Buffer) => (stdout += chunk.toString('utf8')));
    child.stderr.on('data', (chunk: Buffer) => {
        stderr += chunk.toString('utf8');
        for (const listener of listeners) {
            listener();
        }
    });
    const done = new Promise<{ code: number; stdout: string; stderr: string }>((resolve) =>
        child.once('close', (code) => resolve({ code: code ?? -1, stdout, stderr })),
    );
    return {
        done,
        kill: () => child.kill('SIGTERM'),
        stderrMatch: (pattern) =>
            new Promise((resolve, reject) => {
                const timer = setTimeout(
                    () => reject(new Error(`no stderr line matched ${String(pattern)}:\n${stderr}`)),
                    30_000,
                );
                const check = () => {
                    const found = pattern.exec(stderr);
                    if (found !== null) {
                        clearTimeout(timer);
                        resolve(found);
                    }
                };
                listeners.push(check);
                check();
            }),
    };
}
