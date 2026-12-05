// Reads the pins of an `.oxabl/cache.toml` the owner drops or pastes, to re-pin a vault from it.
// Only the keys the file holds are read: `tenant`, `cache`, and `issuer`, `loopback_client_id` and
// `client_id` of `[login]`.
import { CACHE_TOML_BYTES_MAX } from './limits';

export interface RepoPins {
    readonly tenant: string;
    readonly cache: string;
    readonly issuer: string;
    /**
     * The client id join tokens carry: `loopback_client_id`, else `client_id`; `null` when the file
     * names neither, which is the tenant's default audience.
     */
    readonly clientId: string | null;
}

const LINE = /^([A-Za-z_][\w-]*)\s*=\s*"((?:[^"\\]|\\.)*)"\s*(?:#.*)?$/u;

function unescape(text: string): string | null {
    try {
        return JSON.parse(`"${text}"`) as string;
    } catch {
        return null;
    }
}

/** The pins of the file, or why it cannot re-pin a vault. */
export function readCacheToml(text: string): { ok: true; pins: RepoPins } | { ok: false; problem: string } {
    if (text.length > CACHE_TOML_BYTES_MAX) {
        return { ok: false, problem: 'The file is too large to be a cache.toml.' };
    }
    const top = new Map<string, string>();
    const login = new Map<string, string>();
    let table: Map<string, string> | null = top;
    for (const raw of text.split(/\r?\n/u)) {
        const line = raw.trim();
        if (line === '' || line.startsWith('#')) {
            continue;
        }
        if (line.startsWith('[')) {
            table = line === '[login]' ? login : null;
            continue;
        }
        const match = LINE.exec(line);
        const value = match?.[2] === undefined ? null : unescape(match[2]);
        if (table !== null && match?.[1] !== undefined && value !== null) {
            table.set(match[1], value);
        }
    }
    const tenant = top.get('tenant');
    const cache = top.get('cache');
    const issuer = login.get('issuer');
    if (tenant === undefined || cache === undefined) {
        return { ok: false, problem: 'The file names no tenant or no cache.' };
    }
    if (issuer === undefined) {
        return { ok: false, problem: 'The file has no [login] issuer, so it pins no sign-in.' };
    }
    const clientId = login.get('loopback_client_id') ?? login.get('client_id') ?? null;
    return { ok: true, pins: { tenant, cache, issuer, clientId } };
}
