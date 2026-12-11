import type { Locator, Page } from '@playwright/test';
import { expect, policyTest as test } from './support/fixtures';
import { openCache, panel, signIn } from './support/flows';
import { ownerKeyText, signInWith } from './support/members';

const OWNER_KEY_HEX = '07'.repeat(32);

/** The value beside a label in a panel of labelled values. */
function fact(section: Locator, term: string): Locator {
    return section.locator(`dt:text-is("${term}") + dd`);
}

async function expectNeeds(page: Page, titles: readonly string[], needs: string): Promise<void> {
    await Promise.all(
        titles.map(async (title) => {
            const section = panel(page, title);
            await expect(section).toContainText(needs);
            await expect(section.locator('[data-state=needs-admin]')).toBeVisible();
            await expect(section.getByRole('alert')).toHaveCount(0);
        }),
    );
}

test('the caches page links each cache name to its page', async ({ page, app, world }) => {
    await signIn(page, app, world);

    await page.getByRole('link', { name: 'Docs site', exact: true }).click();

    await expect(page).toHaveURL(`${app.origin}/caches/${world.caches['Docs site']}`);
    await expect(page.getByRole('heading', { name: 'Docs site', level: 1 })).toBeVisible();
    await page.getByRole('link', { name: 'Back to all caches' }).click();
    await expect(page).toHaveURL(`${app.origin}/caches`);
});

test('the cache page shows the connection and the quota of a member who only reads', async ({ page, app, world }) => {
    await signIn(page, app, world);
    await openCache(page);

    const connection = panel(page, 'Connection');
    await expect(fact(connection, 'Server URL')).toHaveText(world.server);
    await expect(fact(connection, 'Tenant id')).toHaveText(world.tenant);
    await expect(fact(connection, 'Cache id')).toHaveText(world.caches['Monorepo main']);
    await expect(fact(connection, 'Display name')).toHaveText('Monorepo main');
    await expect(fact(connection, 'Epoch')).toHaveText('0');
    await expect(fact(connection, 'Roster version')).toHaveText('none yet');
    await expect(fact(connection, 'Object store')).toHaveText('fs');
    await expect(panel(page, 'Quota and usage')).toContainText('20.0 GiB');
});

test('without tenant admin or cache owner, the panels say what they need and the rest still shows', async ({
    page,
    app,
    world,
}) => {
    await signIn(page, app, world);
    await openCache(page);

    await expect(panel(page, 'Connection')).toContainText(world.caches['Monorepo main']);
    await expectNeeds(
        page,
        [
            'Repository file: .oxabl/cache.toml',
            'Owner public keys',
            'Tokens',
            'Users',
            'Grants',
            'OIDC issuers',
            'OIDC policies',
        ],
        'This needs a tenant admin',
    );
    await expectNeeds(page, ['Owner key', 'Join requests'], 'This needs a cache owner');
    await expect(page.getByTestId('cache-toml')).toHaveCount(0);
});

test('a tenant admin and cache owner sees every panel, and cache.toml matches the server', async ({
    page,
    app,
    world,
}) => {
    const main = world.caches['Monorepo main'];
    const other = world.caches['Docs site'];
    await world.asAdmin('POST', '/v1/tenant/tokens', {
        name: 'ci-main',
        scopes: ['read'],
        caches: [main],
        expires_in_days: 6,
    });
    await world.asAdmin('POST', '/v1/tenant/tokens', {
        name: 'other-cache-token',
        scopes: ['read'],
        caches: [other],
        expires_in_days: 6,
    });
    await world.asAdmin('POST', '/v1/tenant/oidc/policies', {
        name: 'main-branch',
        issuer: world.idp.issuer,
        claims: { sub: 'repo:acme/main' },
        grants: [{ cache: main, scopes: ['read'] }],
    });
    const subject = await signInWith(page, app, world, [
        { cache: null, scopes: ['tenant:admin'] },
        { cache: main, scopes: ['read', 'cache:admin'] },
    ]);
    await openCache(page);

    const keys = panel(page, 'Owner public keys');
    await expect(keys).toContainText(ownerKeyText(OWNER_KEY_HEX));
    await expect(keys).toContainText(OWNER_KEY_HEX);

    const tokens = panel(page, 'Tokens');
    await expect(tokens.getByRole('row', { name: /ci-main/u })).toContainText('in 5 days');
    await expect(tokens.getByRole('row', { name: /ci-main/u })).toContainText('read on this cache');
    await expect(tokens.getByRole('row', { name: /admin/u }).first()).toContainText('every cache');
    await expect(tokens).not.toContainText('other-cache-token');

    const users = panel(page, 'Users');
    await expect(users.getByRole('row', { name: new RegExp(subject, 'u') })).toContainText('cache:admin');
    await expect(panel(page, 'Grants')).toContainText('this cache');
    await expect(panel(page, 'OIDC issuers')).toContainText(world.idp.issuer);
    await expect(panel(page, 'OIDC issuers')).toContainText('custom');
    await expect(panel(page, 'OIDC policies')).toContainText('main-branch');
    await expect(panel(page, 'Owner key').getByRole('button', { name: 'Make the owner key' })).toBeVisible();
    await expect(panel(page, 'Join requests')).toContainText('No join request is pending.');
    await expect(page.getByTestId('pending-badge')).toHaveCount(0);

    const expected = [
        `server = "${world.server}"`,
        `tenant = "${world.tenant}"`,
        `cache = "${main}"`,
        `owner_keys = ["${ownerKeyText(OWNER_KEY_HEX)}"]`,
        'min_roster_version = 1',
        '',
        '[login]',
        `issuer = "${world.idp.issuer}"`,
        `client_id = "oxabl-cache:${world.tenant}"`,
        '',
    ].join('\n');
    await expect(page.getByTestId('cache-toml')).toHaveText(expected);
    await expect(panel(page, 'Repository file: .oxabl/cache.toml')).toContainText('no roster yet');

    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await page.getByRole('button', { name: 'Copy cache.toml' }).click();
    await expect(page.getByText('Copied.')).toBeVisible();
    expect(await page.evaluate(async () => navigator.clipboard.readText())).toBe(expected);
});

test('the cache.toml panel offers the file with and without [login], and says which client reads the table', async ({
    page,
    app,
    world,
}) => {
    const main = world.caches['Monorepo main'];
    await signInWith(page, app, world, [
        { cache: null, scopes: ['tenant:admin'] },
        { cache: main, scopes: ['read', 'cache:admin'] },
    ]);
    await openCache(page);

    const top = [
        `server = "${world.server}"`,
        `tenant = "${world.tenant}"`,
        `cache = "${main}"`,
        `owner_keys = ["${ownerKeyText(OWNER_KEY_HEX)}"]`,
        'min_roster_version = 1',
        '',
    ];
    const withLogin = [
        ...top,
        '[login]',
        `issuer = "${world.idp.issuer}"`,
        `client_id = "oxabl-cache:${world.tenant}"`,
        '',
    ].join('\n');
    const withoutLogin = top.join('\n');
    const file = panel(page, 'Repository file: .oxabl/cache.toml');
    const variants = file.getByRole('radiogroup', { name: 'Sign-in table' });

    await expect(file.getByTestId('login-min-client')).toHaveText(
        'The [login] table pins where people sign in. It needs oxabl-cache-client 0.4.0 or later: an older client, ' +
            'including every oxabl release that embeds one, refuses the whole file and turns the remote cache off. ' +
            'Commit the file without [login] while any developer or CI job still runs an older client; until you ' +
            'add the table, join and login need --issuer, and owner vault and approve do not run.',
    );
    await expect(variants.getByRole('radio', { name: 'With [login]' })).toBeChecked();
    await expect(file.getByTestId('cache-toml')).toHaveText(withLogin);

    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await variants.getByRole('radio', { name: 'Without [login]' }).click();
    await expect(file.getByTestId('cache-toml')).toHaveText(withoutLogin);
    await file.getByRole('button', { name: 'Copy cache.toml' }).click();
    await expect(file.getByText('Copied.')).toBeVisible();
    expect(await page.evaluate(async () => navigator.clipboard.readText())).toBe(withoutLogin);

    await variants.getByRole('radio', { name: 'With [login]' }).click();
    await expect(file.getByTestId('cache-toml')).toHaveText(withLogin);
    await file.getByRole('button', { name: 'Copy cache.toml' }).click();
    await expect(file.getByText('Copied.')).toBeVisible();
    expect(await page.evaluate(async () => navigator.clipboard.readText())).toBe(withLogin);
});

test('a cache the server does not know is a 404 page, and a bad address never reaches it', async ({
    page,
    app,
    world,
}) => {
    await signIn(page, app, world);

    const unknown = await page.goto(`${app.origin}/caches/c_00000000000000000000000000`);
    expect(unknown?.status()).toBe(404);
    await expect(page.getByText('Not Found')).toBeVisible();
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(0);

    const malformed = await page.goto(`${app.origin}/caches/..%2F..%2Fv1%2Fme`);
    expect(malformed?.status()).toBe(404);
    await expect(page.getByText('Not Found')).toBeVisible();
});

test('a guest asking for a cache page goes to sign-in', async ({ page, app, world }) => {
    await page.goto(`${app.origin}/caches/${world.caches['Monorepo main']}?tenant=${world.tenant}`);

    await expect(page).toHaveURL(`${app.origin}/sign-in?tenant=${world.tenant}`);
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
});

test('the cache page holds no session token and no ID token', async ({ page, app, world }) => {
    await signInWith(page, app, world, [
        { cache: null, scopes: ['tenant:admin'] },
        { cache: world.caches['Monorepo main'], scopes: ['read', 'cache:admin'] },
    ]);
    await openCache(page);
    await expect(panel(page, 'Tokens')).toBeVisible();

    const content = await page.content();
    expect(content, 'no session token in the page').not.toMatch(/oxs_/u);
    expect(content, 'no ID token in the page').not.toMatch(/eyJ[\w-]+\.[\w-]+\.[\w-]*/u);
});

test('a tenant admin without a grant opens a cache and gives it its own limit or lets it follow the tenant', async ({
    page,
    app,
    world,
}) => {
    await signInWith(page, app, world, [{ cache: null, scopes: ['tenant:admin'] }]);
    await openCache(page, 'Docs site');

    await expect(panel(page, 'Connection')).toContainText(world.caches['Docs site']);
    await expect(page.getByTestId('cache-toml')).toBeVisible();
    await expectNeeds(page, ['Join requests'], 'This needs a cache owner');
    await expect(panel(page, 'Owner key').locator('[data-state=take-owner-scope]')).toBeVisible();
    const quota = panel(page, 'Quota and usage');
    await expect(fact(quota, 'Hard quota')).toHaveText("20.0 GiB, the tenant's: it follows the tenant's quota");
    await expect(quota.getByRole('button', { name: "Follow the tenant's quota" })).toHaveCount(0);

    await quota.getByLabel('Own limit in GiB').fill('2.5');
    await quota.getByRole('button', { name: "Set this cache's limit" }).click();
    await expect(fact(panel(page, 'Quota and usage'), 'Hard quota')).toHaveText("2.5 GiB, this cache's own limit");
    await expect(panel(page, 'Quota and usage').getByRole('status')).toContainText('its own hard quota now');

    await world.setTenantQuota(2 ** 30);
    try {
        await page.reload();
        await expect(fact(panel(page, 'Quota and usage'), 'Hard quota')).toHaveText(
            "1.0 GiB, the tenant's, which is below this cache's own limit of 2.5 GiB",
        );
    } finally {
        await world.setTenantQuota(null);
    }
    await page.reload();
    await expect(fact(panel(page, 'Quota and usage'), 'Hard quota')).toHaveText("2.5 GiB, this cache's own limit");

    await panel(page, 'Quota and usage').getByRole('button', { name: "Follow the tenant's quota" }).click();
    await expect(fact(panel(page, 'Quota and usage'), 'Hard quota')).toHaveText(
        "20.0 GiB, the tenant's: it follows the tenant's quota",
    );
    await expect(panel(page, 'Quota and usage').getByRole('status')).toContainText('follows the tenant');
});
