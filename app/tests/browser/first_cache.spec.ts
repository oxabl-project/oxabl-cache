import { randomBytes } from 'node:crypto';
import type { Page } from '@playwright/test';
import { startApp } from './support/app';
import { expect, policyTest as test } from './support/fixtures';
import { panel } from './support/flows';
import { newSubject, signInWith } from './support/members';
import { cachePage, ownerPanel } from './support/owner';
import { startRefusingProxy } from './support/refusing_proxy';
import { namePair, openWizard, testSignIn } from './support/wizard';
import type { World } from './support/world';

const CACHE_ID = /\/caches\/(c_[0-9a-z]{26})$/u;
const INSTALL = 'cargo install --locked --git https://github.com/oxabl-project/oxabl-cache oxabl-cache-cli';

/** Creates a cache from the caches page and waits for the sign-in that gives the owner's scopes. */
async function createCache(page: Page, name: string): Promise<void> {
    await page.getByLabel('Cache name').fill(name);
    await page.getByRole('button', { name: 'Create the cache' }).click();
    await expect(page.getByText("You hold the owner's scopes on the cache now.")).toBeVisible({ timeout: 30_000 });
}

/** Signs in again as `subject` and waits for the new cache's page; returns its id. */
async function signInAgain(page: Page, world: World, subject: string, name: string, clientId?: string) {
    await world.idp.signInWith('echo', subject, clientId);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible();
    return CACHE_ID.exec(new URL(page.url()).pathname)?.[1] ?? '';
}

/** Makes the first owner on the cache's page and returns the owner's signing key, in hex. */
async function makeFirstOwner(page: Page): Promise<string> {
    await ownerPanel(page).getByRole('button', { name: 'Make the owner key' }).click();
    await expect(page.getByTestId('new-passphrase')).toBeVisible({ timeout: 30_000 });
    await page.getByRole('button', { name: 'I have kept the passphrase' }).click();
    await expect(ownerPanel(page).locator('[data-state=unlocked]')).toBeVisible();
    return (await page.getByTestId('owner-signing-key').textContent()) ?? '';
}

test('a tenant admin creates a cache in the browser and its first owner key is its only one', async ({
    page,
    app,
    world,
}) => {
    test.setTimeout(90_000);
    const subject = await signInWith(page, app, world, [{ cache: null, scopes: ['tenant:admin'] }]);
    const name = `First ${randomBytes(4).toString('hex')}`;
    await expect(page.getByRole('region', { name: 'Your first cache' }), 'the tenant has caches').toHaveCount(0);

    await createCache(page, name);
    expect(new URL(page.url()).searchParams.get('reason')).toBe('owner_scope');
    const cache = await signInAgain(page, world, subject, name);
    expect(cache).toMatch(/^c_/u);
    expect(page.url()).toBe(cachePage(app, cache));
    const placeholder = (await world.asAdmin('GET', `/v1/tenant/caches/${cache}/owner-keys`)) as {
        owner_keys: string[];
    };
    expect(placeholder.owner_keys, 'the cache was created with one placeholder key').toHaveLength(1);
    await expect(panel(page, 'Next steps').getByText(INSTALL)).toBeVisible();
    await expect(
        panel(page, 'Next steps').getByText(`oxabl-cache login --server ${world.server} --tenant ${world.tenant}`),
        'the guide names the server and the tenant, so no cache.toml is needed to sign in',
    ).toBeVisible();

    const signingKey = await makeFirstOwner(page);

    const keys = (await world.asAdmin('GET', `/v1/tenant/caches/${cache}/owner-keys`)) as { owner_keys: string[] };
    expect(keys.owner_keys, 'the first owner key replaced the placeholder').toEqual([signingKey]);
    const roster = await world.roster(cache);
    expect(roster.version).toBe(1);
    expect(roster.members).toEqual([{ label: 'owner', role: 'owner' }]);
    await page.reload();
    await expect(page.getByTestId('cache-toml')).toContainText('min_roster_version = 1');
});

test('a tenant admin without the owner scopes on a cache with no owner takes them and makes the owner', async ({
    page,
    app,
    world,
}) => {
    test.setTimeout(90_000);
    const name = `Cache ${newSubject()}`;
    const cache = await world.newCache(name);
    const subject = await signInWith(page, app, world, [{ cache: null, scopes: ['tenant:admin'] }]);

    // The cache's own page needs a scope on it; the caches page lists it for a tenant admin. The
    // cache holds an owner key already, so the server wants the admin's word first.
    const take = page.getByRole('button', { name: `Take the owner's scopes on ${name}` });
    await take.click();
    await expect(page.getByTestId('owner-keys-warning')).toContainText('1 owner key but no roster');
    await expect(take, 'the second step is not taken yet').toBeDisabled();
    await page.getByRole('checkbox').click();
    await take.click();
    await expect(page.getByText("You hold the owner's scopes on the cache now.")).toBeVisible();
    await world.idp.signInWith('echo', subject);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page).toHaveURL(cachePage(app, cache));
    await expect(page.getByRole('button', { name: `Take the owner's scopes on ${name}` })).toHaveCount(0);

    await makeFirstOwner(page);
    expect((await world.roster(cache)).version).toBe(1);
});

test('the cache page of a tenant admin without the owner scopes offers them, and asks first when the cache has a key', async ({
    page,
    app,
    world,
}) => {
    const cache = await world.newCache(`Cache ${newSubject()}`);
    await signInWith(page, app, world, [
        { cache: null, scopes: ['tenant:admin'] },
        { cache, scopes: ['read'] },
    ]);

    await page.goto(cachePage(app, cache));
    const panel = ownerPanel(page).locator('[data-state=take-owner-scope]');
    await expect(panel).toContainText('This cache has no roster yet');
    const take = panel.getByRole('button', { name: "Take the owner's scopes" });
    await take.click();
    await expect(page.getByTestId('owner-keys-warning')).toContainText('may be publishing it from the command line');
    await expect(take).toBeDisabled();
    await page.getByRole('checkbox').click();
    await expect(take).toBeEnabled();
});

test('a recovery whose grant the server refuses lands on the caches page with its notice, and works on a retry', async ({
    page,
    world,
}) => {
    test.setTimeout(90_000);
    // The app's calls to the cache server do not pass the browser, so this test's app talks to the
    // server through a proxy that refuses the grant once.
    const proxy = await startRefusingProxy(world.server);
    let app: Awaited<ReturnType<typeof startApp>> | undefined;
    let failure: unknown = null;
    try {
        app = await startApp(proxy.url);
        const name = `Cache ${newSubject()}`;
        const cache = await world.newCache(name);
        const subject = await signInWith(page, app, world, [{ cache: null, scopes: ['tenant:admin'] }]);

        proxy.refuseGrants(true);
        const take = page.getByRole('button', { name: `Take the owner's scopes on ${name}` });
        await take.click();
        await page.getByRole('checkbox').click();
        await take.click();
        const notice = page.locator('[data-state=flash]');
        await expect(notice).toContainText(`The owner's scopes on ${name} could not be granted`);
        await expect(notice).toContainText('the cache server answered 503');
        await expect(page).toHaveURL(`${app.origin}/caches`);
        expect(proxy.refused(), 'the app asked for the grant and the server refused it').toBe(1);

        proxy.refuseGrants(false);
        await take.click();
        await page.getByRole('checkbox').click();
        await take.click();
        await expect(page.getByText("You hold the owner's scopes on the cache now.")).toBeVisible();
        await world.idp.signInWith('echo', subject);
        await page.getByRole('button', { name: 'Sign in' }).click();
        await expect(page).toHaveURL(cachePage(app, cache));
    } catch (error) {
        failure = error;
    }
    // Both always stop; the test's own failure wins over a failed stop.
    const stopped = await Promise.allSettled([app?.stop(), proxy.stop()]);
    if (failure !== null) {
        throw failure;
    }
    const failed = stopped.find((result) => result.status === 'rejected');
    if (failed !== undefined) {
        throw failed.reason;
    }
});

test('the recovery button follows only an address of the app itself', async ({ page, app, world }) => {
    const name = `Cache ${newSubject()}`;
    await world.newCache(name);
    await signInWith(page, app, world, [{ cache: null, scopes: ['tenant:admin'] }]);

    const left: string[] = [];
    await page.route(/^https?:\/\/example\.test\//u, async (route) => {
        left.push(route.request().url());
        await route.abort();
    });
    const before = page.url();
    const take = page.getByRole('button', { name: `Take the owner's scopes on ${name}` });
    for (const location of [
        '//example.test/elsewhere',
        '/\\example.test/elsewhere',
        '/\t/example.test/elsewhere',
        '/\n\\example.test/elsewhere',
        '/.//example.test/elsewhere',
        '/..//example.test/elsewhere',
        '/./%2E%2E//example.test/elsewhere',
        '/.//\\example.test/elsewhere',
        '/./\t/example.test/elsewhere',
        'https://example.test/elsewhere',
    ]) {
        await page.route('**/caches/*/owner-scope', async (route) =>
            route.fulfill({ json: { location }, contentType: 'application/json' }),
        );
        await take.click();
        await expect(page.getByRole('alert').filter({ hasText: 'outside itself' }), location).toBeVisible();
        expect(page.url(), location).toBe(before);
        await page.unroute('**/caches/*/owner-scope');
    }
    expect(left, 'the browser asked for no address outside the app').toEqual([]);
});

test('the recovery button shows why when the session has ended', async ({ page, app, world }) => {
    const name = `Cache ${newSubject()}`;
    await world.newCache(name);
    await signInWith(page, app, world, [{ cache: null, scopes: ['tenant:admin'] }]);

    await page.route('**/caches/*/owner-scope', async (route) =>
        route.fulfill({
            status: 401,
            json: { message: 'Sign in to the cache again.' },
            contentType: 'application/json',
        }),
    );
    await page.getByRole('button', { name: `Take the owner's scopes on ${name}` }).click();
    await expect(page.getByRole('alert').filter({ hasText: 'Sign in to the cache again.' })).toBeVisible();
});

test('the sign-in settings of a member who is not a tenant admin lead to the sign-in, and the sign-in back', async ({
    page,
    app,
    world,
}) => {
    const subject = await signInWith(page, app, world, []);

    await page.goto(`${app.origin}/settings/sign-in`);
    const denied = page.locator('[data-state=needs-tenant-admin]');
    await expect(denied).toContainText('Your cache session is not one');
    await denied.getByRole('link', { name: 'Sign in as a tenant administrator' }).click();
    await expect(page.getByRole('status')).toContainText('Sign in to the caches as a tenant administrator');
    await world.idp.signInWith('echo', subject);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page).toHaveURL(`${app.origin}/settings/sign-in`);
    await expect(page.locator('[data-state=needs-tenant-admin]')).toBeVisible();
});

test('the sign-in page says the owner scopes were taken only after a tenant admin took them', async ({ page, app }) => {
    await page.goto(`${app.origin}/sign-in?reason=owner_scope`);
    await expect(page.getByRole('heading', { name: 'Sign in', level: 1 })).toBeVisible();
    await expect(page.getByRole('status')).not.toContainText("You hold the owner's scopes");
});

test('a member who is not a tenant admin creates no cache and takes no owner scopes', async ({ page, app, world }) => {
    const cache = await world.newCache(`Cache ${newSubject()}`);
    await signInWith(page, app, world, [{ cache, scopes: ['read'] }]);

    await expect(page.getByRole('region', { name: 'Create a cache' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: /^Take the owner's scopes/u })).toHaveCount(0);
    await expect(page.getByRole('link', { name: 'Sign-in settings' })).toHaveCount(0);
    await page.goto(cachePage(app, cache));
    await expect(ownerPanel(page).getByRole('button', { name: "Take the owner's scopes" })).toHaveCount(0);
    await expect(page.getByRole('region', { name: 'Next steps' })).toHaveCount(0);
    await expect(page.getByLabel('Cache name')).toHaveCount(0);
});

test('after the identity provider wizard, the owner finds the sign-in settings and creates the first cache', async ({
    page,
    hostedApp: app,
    world,
}) => {
    test.setTimeout(120_000);
    const id = await openWizard(page, app);
    const base = `${app.origin}/orgs/${id}`;
    const nav = page.getByRole('navigation', { name: 'Organization' });
    await page.goto(base);
    await expect(nav.getByRole('link', { name: 'caches' })).toBeVisible();
    await expect(nav.getByRole('link', { name: 'sign-in settings' }), 'no tenant yet').toHaveCount(0);
    await page.goto(`${base}/identity-provider`);
    const subject = `owner-${randomBytes(6).toString('hex')}`;
    const clientId = await namePair(page, world);
    await testSignIn(page, world, clientId, subject);
    await page.getByRole('button', { name: 'Create the tenant' }).click();
    await expect(page.locator('[data-state=done]')).toBeVisible();

    const next = page.getByRole('region', { name: 'Next: your first cache' });
    await expect(next.getByRole('link', { name: 'Create the first cache' })).toHaveAttribute(
        'href',
        `/orgs/${id}/caches`,
    );
    await page.goto(base);
    await expect(nav.getByRole('link', { name: 'sign-in settings' })).toHaveAttribute(
        'href',
        `/orgs/${id}/settings/sign-in`,
    );
    await nav.getByRole('link', { name: 'sign-in settings' }).click();
    await expect(page.getByRole('heading', { name: 'Sign-in settings', level: 1 })).toBeVisible();

    await page.goto(`${base}/caches`);
    await expect(page.locator('[data-state=no-cache]')).toHaveText(
        'This account sees no cache yet. Create the first one below.',
    );
    const guide = page.getByRole('region', { name: 'Your first cache' });
    await expect(guide.getByTestId('first-cache-guide').locator('li')).toHaveCount(7);
    await expect(guide.getByText(INSTALL)).toBeVisible();
    await expect(guide.locator('[data-step=cache-toml]')).toContainText(
        'Its [login] table needs oxabl-cache-client 0.4.0 or later, and an older client, such as an oxabl release ' +
            'that embeds one, turns the remote cache off: the page also offers the file without the table.',
    );
    await expect(guide.getByText(/^oxabl-cache login --server https?:\/\/\S+ --tenant t_[0-9a-z]{26}$/u)).toBeVisible();
    await expect(guide.getByRole('link', { name: 'sign-in settings' })).toHaveAttribute(
        'href',
        `/orgs/${id}/settings/sign-in`,
    );

    await createCache(page, 'First cache');
    expect(new URL(page.url()).pathname).toBe(`/orgs/${id}/sign-in`);
    const cache = await signInAgain(page, world, subject, 'First cache', clientId);
    expect(page.url()).toBe(`${base}/caches/${cache}`);
    await makeFirstOwner(page);
    await page.reload();
    await expect(panel(page, 'Owner public keys').locator('tbody tr')).toHaveCount(1);
    await expect(page.getByTestId('cache-toml')).toContainText('min_roster_version = 1');

    // Signed out of the cache session, an owner of the organization still finds the tenant's settings.
    await page.goto(base);
    await page.getByRole('button', { name: 'sign out' }).click();
    await expect(page.getByText('You are signed out.')).toBeVisible();
    await page.goto(base);
    await expect(page.getByRole('link', { name: 'Sign-in settings', exact: true })).toBeVisible();
    await nav.getByRole('link', { name: 'sign-in settings' }).click();
    await expect(page).toHaveURL(`${base}/sign-in`);
    await expect(page.getByRole('heading', { name: 'Sign in', level: 1 })).toBeVisible();
});
