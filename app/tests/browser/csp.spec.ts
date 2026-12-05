import type { Page } from '@playwright/test';
import { expect, policyTest, test } from './support/fixtures';
import { openCache, panel, signIn, signInAsAdmin, signInUrl } from './support/flows';
import { makeOwner, newOwnedCache } from './support/owner';
import { mailedLink, newEmail, verifiedAccount } from './support/accounts';
import { invite, newOrganization } from './support/organizations';
import { confirmPassword } from './support/wizard';
import { operatorAccount } from './support/console';

const HEADERS = {
    'cross-origin-opener-policy': 'same-origin',
    'referrer-policy': 'no-referrer',
};

const DIRECTIVES = [
    "default-src 'none'",
    /^script-src 'nonce-[\w-]+' 'strict-dynamic' 'wasm-unsafe-eval'$/,
    /^style-src 'self' 'nonce-[\w-]+'$/,
    "img-src 'self' data:",
    "font-src 'self'",
    // The sign-in and cache pages add the tenant's identity provider and its token endpoint
    // (checked below).
    /^connect-src 'self'( https:\/\/idp-\d+\.test https:\/\/token\.idp-\d+\.test)?$/,
    "worker-src 'self'",
    "frame-ancestors 'none'",
    "base-uri 'none'",
    "form-action 'self'",
    "require-trusted-types-for 'script'",
    'trusted-types oxabl-worker',
];

/** The headers of a page response, and its policy, directive by directive. */
function expectLockedDown(path: string, headers: Record<string, string>): string {
    for (const [name, value] of Object.entries(HEADERS)) {
        expect(headers[name], `${path} ${name}`).toBe(value);
    }
    const policy = headers['content-security-policy'] ?? '';
    const directives = policy.split('; ');
    expect(directives, `${path} directives`).toHaveLength(DIRECTIVES.length);
    DIRECTIVES.forEach((expected, index) => {
        const actual = directives[index] ?? '';
        if (typeof expected === 'string') {
            expect(actual).toBe(expected);
        } else {
            expect(actual).toMatch(expected);
        }
    });
    return policy;
}

function nonceOf(policy: string): string {
    const nonce = /script-src 'nonce-([\w-]+)'/.exec(policy)?.[1];
    expect(nonce).toBeDefined();
    return nonce ?? '';
}

/** What every page of the app carries: the fixed headers, the policy's directives, and one nonce on every script. */
async function expectPolicy(page: Page, address: string): Promise<string> {
    const response = await page.goto(address);
    expect(response).not.toBeNull();
    const policy = expectLockedDown(new URL(address).pathname, response?.headers() ?? {});

    const nonce = nonceOf(policy);
    const body = (await response?.text()) ?? '';
    expect(body).toContain(`<script type="module" src="/build/assets/app-`);
    expect(body).not.toMatch(new RegExp(`<script(?![^>]*nonce="${nonce}")[^>]*src=`));
    // Inertia's page data is an `application/json` data block, which the browser never runs.
    const inlineScripts = (body.match(/<script\b[^>]*>/g) ?? []).filter(
        (script) => !/\bsrc\s*=/.test(script) && !/\btype\s*=\s*["']?application\/json\b/i.test(script),
    );
    for (const script of inlineScripts) {
        expect(script, 'an inline script carries the nonce of its request').toContain(`nonce="${nonce}"`);
    }

    return nonce;
}

policyTest('every page carries the headers and the one nonce of its request', async ({ page, app, world }) => {
    const nonces = new Set<string>();
    const pages = ['/', `/sign-in?tenant=${world.tenant}`, '/sign-in/callback', '/nothing-here'];
    for (const path of pages) {
        nonces.add(await expectPolicy(page, `${app.origin}${path}`));
    }
    expect(nonces.size, 'a new nonce for every request').toBe(pages.length);
});

policyTest('every page of the hosted service carries the headers and one nonce', async ({ page, hostedApp }) => {
    const nonces = new Set<string>();
    const pages = ['/', '/sign-up', '/log-in', '/forgot-password', '/reset-password'];
    for (const path of pages) {
        nonces.add(await expectPolicy(page, `${hostedApp.origin}${path}`));
    }
    await verifiedAccount(page, hostedApp);
    const id = await newOrganization(page, hostedApp, 'Policy Works');
    await invite(page, hostedApp, id, newEmail(), 'member');
    await page.goto(await mailedLink(hostedApp, 'invitations'));
    await confirmPassword(page, hostedApp);
    const accountPages = [
        '/account',
        '/account/two-factor',
        '/confirm-password',
        '/orgs',
        '/orgs/create',
        `/orgs/${id}`,
        `/orgs/${id}/members`,
        `/orgs/${id}/invitations`,
        `/orgs/${id}/audit-log`,
        `/orgs/${id}/notices`,
        `/orgs/${id}/billing`,
        `/orgs/${id}/sign-in`,
        `/orgs/${id}/identity-provider`,
        `/orgs/${id}/deletion`,
        '/invitation',
    ];
    for (const path of accountPages) {
        nonces.add(await expectPolicy(page, `${hostedApp.origin}${path}`));
    }
    expect(nonces.size, 'a new nonce for every request').toBe(pages.length + accountPages.length);
});

policyTest(
    'every page of the operator console carries the headers and one nonce',
    async ({ page, hostedApp, world }) => {
        const tenant = await world.newTenant(`policy-${String(Date.now())}`);
        await operatorAccount(page, hostedApp);
        const pages = ['/console', '/console?status=suspended', `/console/tenants/${tenant}`, '/console/health'];
        const nonces = new Set<string>();
        for (const path of pages) {
            nonces.add(await expectPolicy(page, `${hostedApp.origin}${path}`));
        }
        expect(nonces.size, 'a new nonce for every request').toBe(pages.length);
    },
);

policyTest(
    'the cache page carries the headers and its own nonce, and may reach the tenant’s identity provider',
    async ({ page, app, world }) => {
        await signIn(page, app, world);

        const first = await expectPolicy(page, `${app.origin}/caches/${world.caches['Monorepo main']}`);
        const response = await page.goto(`${app.origin}/caches/${world.caches['Docs site']}`);
        const policy = expectLockedDown('/caches/…', response?.headers() ?? {});

        expect(nonceOf(policy), 'a new nonce for every request').not.toBe(first);
        const issuer = new URL(world.idp.issuer).origin;
        expect(policy, 'the issuer, its token endpoint and its key set, where an owner reads keys').toContain(
            `connect-src 'self' ${issuer} ${world.idp.tokenOrigin};`,
        );
        await expect(page.getByRole('heading', { name: 'Docs site', level: 1 })).toBeVisible();
    },
);

policyTest('a visit to a cache page from the caches page is a full page load', async ({ page, app, world }) => {
    await signIn(page, app, world);
    const documents: string[] = [];
    page.on('response', (response) => {
        if (response.request().resourceType() === 'document') {
            documents.push(new URL(response.url()).pathname);
        }
    });

    await openCache(page, 'Docs site');

    expect(documents, 'the browser loaded the cache page as a document, with its own policy').toEqual([
        `/caches/${world.caches['Docs site']}`,
    ]);
});

policyTest('only the sign-in page may reach the identity provider', async ({ page, app, world }) => {
    const policyOf = async (path: string): Promise<string> =>
        (await page.goto(`${app.origin}${path}`))?.headers()['content-security-policy'] ?? '';
    const issuer = new URL(world.idp.issuer).origin;

    expect(await policyOf(`/sign-in?tenant=${world.tenant}`)).toContain(
        `connect-src 'self' ${issuer} ${world.idp.tokenOrigin};`,
    );
    expect(await policyOf('/')).toContain("connect-src 'self';");
    await signIn(page, app, world);
    expect(await policyOf('/caches')).toContain("connect-src 'self';");
});

policyTest(
    'the sign-in settings page may reach the identity provider, where a check starts',
    async ({ page, app, world }) => {
        await signInAsAdmin(page, app, world);

        const response = await page.goto(`${app.origin}/settings/sign-in`);

        const policy = expectLockedDown('/settings/sign-in', response?.headers() ?? {});
        const issuer = new URL(world.idp.issuer).origin;
        expect(policy).toContain(`connect-src 'self' ${issuer} ${world.idp.tokenOrigin};`);
        await expect(page.getByRole('heading', { name: 'Access policies' })).toBeVisible();
        await expect(page.getByRole('rowheader', { name: 'readers' })).toBeVisible();
    },
);

policyTest('a token endpoint on a second origin passes the policy', async ({ page, app, world }) => {
    const callbackPolicies: string[] = [];
    const tokenRequests: string[] = [];
    page.on('response', (response) => {
        if (response.url().startsWith(`${app.origin}/sign-in/callback?`)) {
            callbackPolicies.push(response.headers()['content-security-policy'] ?? '');
        }
    });
    page.on('request', (request) => {
        if (request.url().startsWith(`${world.idp.tokenOrigin}/`)) {
            tokenRequests.push(`${request.method()} ${new URL(request.url()).pathname}`);
        }
    });

    await signIn(page, app, world);

    expect(new URL(world.idp.tokenOrigin).origin).not.toBe(new URL(world.idp.issuer).origin);
    expect(tokenRequests, 'the browser traded the code at the second origin').toEqual(['POST /people/token']);
    expect(callbackPolicies).toHaveLength(1);
    expect(callbackPolicies[0]).toContain(`${world.idp.tokenOrigin};`);
});

policyTest('a guest goes to the sign-in page without the owner module', async ({ page, app, world }) => {
    await page.goto(`${app.origin}/caches?tenant=${world.tenant}`);

    await expect(page).toHaveURL(signInUrl(app, world));
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Owner key' })).toHaveCount(0);
});

policyTest('the owner worker and its WebAssembly use the fixed static policy', async ({ page, app, world }) => {
    const { cache } = await newOwnedCache(page, app, world);
    const workers: string[] = [];
    page.on('worker', (worker) => workers.push(worker.url()));

    // The fixture checks the worker response and every .wasm response it made.
    await makeOwner(page, app, cache);

    expect(workers, 'the owner module started').toHaveLength(1);
});

policyTest('a member signs in, sees the quota meter and signs out', async ({ page, app, world }) => {
    await signIn(page, app, world);

    await expect(page.getByText(world.caches['Monorepo main'])).toBeVisible();
    await expect(page.getByRole('meter').first()).toBeVisible();
    await openCache(page);

    await page.reload();
    await expect(page.getByRole('heading', { name: 'Monorepo main', level: 1 })).toBeVisible();
    await expect(panel(page, 'Owner key')).toBeVisible();

    await page.getByRole('button', { name: 'sign out' }).click();
    await expect(page.getByText('You are signed out.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
});

test('the policy is enforced: a string script address and an unsafe write are refused', async ({ page, app }) => {
    await page.goto(app.origin);

    const refused = await page.evaluate(() => {
        const attempts: Record<string, string> = {};
        try {
            new Worker('/build/assets/anything.js');
            attempts['worker'] = 'allowed';
        } catch (error) {
            attempts['worker'] = String(error);
        }
        try {
            document.body.innerHTML = '<b>x</b>';
            attempts['innerHTML'] = 'allowed';
        } catch (error) {
            attempts['innerHTML'] = String(error);
        }
        return attempts;
    });

    expect(refused['worker']).toContain('TrustedScriptURL');
    expect(refused['innerHTML']).toContain('TrustedHTML');
});
