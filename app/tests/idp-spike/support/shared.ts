import { writeFileSync } from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { newPerson, run, type Person } from './cli';

const POLICY_MESSAGE = /content security policy|trusted ?type|trustedscript|refused to|violat/i;

/** Every sign that the page broke its own policy: the browser suite's rule, for this page. */
export function watchPolicy(page: Page): string[] {
    const found: string[] = [];
    page.on('console', (message) => {
        if (POLICY_MESSAGE.test(message.text())) {
            found.push(`console ${message.type()}: ${message.text()}`);
        }
    });
    page.on('pageerror', (error) => found.push(`page error: ${error.message}`));
    page.on('requestfailed', (request) => {
        if (/BLOCKED_BY_CSP/.test(request.failure()?.errorText ?? '')) {
            found.push(`request blocked by CSP: ${request.url()}`);
        }
    });
    void page.addInitScript(() => {
        document.addEventListener('securitypolicyviolation', (event) => {
            console.error(
                `securitypolicyviolation: ${event.effectiveDirective} blocked ${event.blockedURI || 'inline'}`,
            );
        });
    });
    return found;
}

/** An access policy that grants read on `caches` to the members whose `claim` holds `value`. */
export const readerPolicy = (issuer: string, name: string, claim: string, value: string, caches: string[]) => ({
    name,
    issuer,
    claim,
    value,
    grants: caches.map((cache) => ({ cache, scopes: ['read'] })),
});

/** A tenant the harness acts in as its administrator. */
export interface Tenant {
    readonly id: string;
    readonly clientId: string;
    /** The directory name of the owner's machine. */
    readonly owner: string;
    /** A call to the cache server as a tenant administrator. */
    readonly asAdmin: (method: string, route: string, body?: unknown) => Promise<unknown>;
}

/** What an owner's repository needs of the identity provider and the stack. */
export interface OwnerSetup {
    readonly dir: string;
    readonly caFile: string;
    readonly serverUrl: string;
    readonly issuer: string;
    /** The claim and value of the access policy that lets the CLI's members read the owner's cache. */
    readonly group: { readonly claim: string; readonly value: string };
}

/** An owner's repository: the owner's identity, a cache the owner's key signs, and `[login]`. */
export async function ownerRepository(
    setup: OwnerSetup,
    withClientId: boolean,
    tenant: Tenant,
    login?: string,
): Promise<{ owner: Person; cache: string; toml: string }> {
    const owner = newPerson(setup.dir, tenant.owner, setup.caFile);
    const made = JSON.parse(
        run(owner, ['identity', 'new', '--file', path.join(owner.dir, 'identity')], ['--json']),
    ) as { signing_key_hex: string };
    const cache = (
        (await tenant.asAdmin('POST', '/v1/tenant/caches', {
            display_name: 'CLI codebase',
            owner_keys: [made.signing_key_hex],
        })) as {
            id: string;
        }
    ).id;
    await tenant.asAdmin(
        'POST',
        '/v1/tenant/access-policies',
        readerPolicy(setup.issuer, 'cli-readers', setup.group.claim, setup.group.value, [cache]),
    );
    const token = (
        (await tenant.asAdmin('POST', '/v1/tenant/tokens', {
            name: 'owner',
            scopes: ['read', 'cache:admin'],
            caches: [cache],
        })) as {
            token: string;
        }
    ).token;
    const tokenFile = path.join(owner.dir, 'token');
    writeFileSync(tokenFile, `${token}\n`, { mode: 0o600 });
    const init = JSON.parse(
        run(
            owner,
            ['init', '--server', setup.serverUrl, '--tenant', tenant.id, '--cache', cache, '--label', 'owner'],
            ['--json', '--token-file', tokenFile],
        ),
    ) as { cache_toml: string };
    const table =
        login ?? `\n[login]\nissuer = "${setup.issuer}"\n${withClientId ? `client_id = "${tenant.clientId}"\n` : ''}`;
    const toml = `${init.cache_toml}${table}`;
    owner.writeCacheToml(toml);
    writeFileSync(path.join(owner.dir, 'token-path'), tokenFile);
    return { owner, cache, toml };
}
