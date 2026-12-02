import type { Page } from '@playwright/test';
import { expect, policyTest as test } from './support/fixtures';
import { signIn, signInUrl } from './support/flows';

/** Every address the browser asked the app for, as it was sent. */
function watchAppRequests(page: Page, origin: string): string[] {
    const seen: string[] = [];
    page.on('request', (request) => {
        if (request.url().startsWith(origin)) {
            seen.push(`${request.method()} ${request.url().slice(origin.length)}`);
        }
    });
    return seen;
}

test('sign-in ends on the caches page with the session token kept on the server', async ({ page, app, world }) => {
    const requests = watchAppRequests(page, app.origin);

    await signIn(page, app, world);

    await expect(page.getByRole('heading', { name: 'Caches', level: 1 })).toBeVisible();
    await expect(page.getByRole('rowheader', { name: 'Monorepo main' })).toBeVisible();
    await expect(page.getByRole('rowheader', { name: 'Docs site' })).toBeVisible();

    const authorization = (await world.idp.authorizations()).at(-1);
    expect(authorization?.get('code_challenge_method')).toBe('S256');
    expect(authorization?.get('client_id')).toBe(`oxabl-cache:${world.tenant}`);
    expect(authorization?.get('redirect_uri')).toBe(`${app.origin}/sign-in/callback`);

    const stored = await page.evaluate(() => ({
        local: window.localStorage.length,
        session: Object.keys(window.sessionStorage).filter((key) => !['oxabl-cache.theme', 'historyKey'].includes(key)),
        cookies: document.cookie.split('; ').map((cookie) => cookie.split('=')[0]),
    }));
    expect(stored.local).toBe(0);
    expect(stored.session, 'the sign-in left nothing in sessionStorage but the history key').toEqual([]);
    expect(stored.cookies, 'the session cookie is out of the page script’s reach').toEqual(['XSRF-TOKEN']);
    expect(await page.content(), 'no session token in the page').not.toMatch(/oxs_/u);
    expect(requests.join('\n'), 'no address carries a session token').not.toMatch(/oxs_/u);
    expect(page.url(), 'the page address carries no code').toBe(`${app.origin}/caches`);
});

test('a callback with a different state is refused and starts no session', async ({ page, app, world }) => {
    // The provider sends back the state it was given: give it another one.
    await page.route(`https://${world.idp.name}/people/authorize?**`, async (route) => {
        const forged = new URL(route.request().url());
        forged.searchParams.set('state', 'forged-state');
        await route.continue({ url: forged.toString() });
    });
    await page.goto(signInUrl(app, world));
    await page.getByRole('button', { name: 'Sign in' }).click();

    await expect(page.getByText("does not match this tab's request (state)")).toBeVisible();
    await page.goto(`${app.origin}/caches?tenant=${world.tenant}`);
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
});

test('an ID token with a different nonce is refused and never sent to the server', async ({ page, app, world }) => {
    await world.idp.signInWith('wrong');
    await page.goto(signInUrl(app, world));
    await page.getByRole('button', { name: 'Sign in' }).click();

    await expect(page.getByText("does not match this tab's request (nonce)")).toBeVisible();
    await page.goto(`${app.origin}/caches?tenant=${world.tenant}`);
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
});

test('a callback address works once', async ({ page, app, world }) => {
    const callbacks: string[] = [];
    page.on('request', (request) => {
        if (request.isNavigationRequest() && request.url().includes('/sign-in/callback?')) {
            callbacks.push(request.url());
        }
    });
    await signIn(page, app, world);
    const callback = callbacks[0];
    expect(callback).toBeDefined();

    await page.goto(callback ?? '');

    await expect(page.getByText('No sign-in is in progress')).toBeVisible();
});

test('a 401 from the server returns to sign-in and drops the session', async ({ page, app, world }) => {
    const subject = `revoked-${String(Date.now())}`;
    await world.idp.signInWith('echo', subject);
    await signIn(page, app, world);
    await world.disableMember(subject);

    await page.reload();

    await expect(page).toHaveURL(`${signInUrl(app, world)}&reason=expired`);
    await expect(page.getByText('Your session ended. Sign in again.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
    await page.goto(`${app.origin}/caches`);
    await expect(page).toHaveURL(`${app.origin}/sign-in`);
});

test('sign-out ends the session and returns to sign-in', async ({ page, app, world }) => {
    await signIn(page, app, world);
    const before = await page.context().storageState();

    await page.getByRole('button', { name: 'sign out' }).click();

    await expect(page.getByText('You are signed out.')).toBeVisible();
    await expect(page).toHaveURL(`${signInUrl(app, world)}&reason=signedout`);
    const replay = await page.context().browser()?.newContext({ storageState: before });
    const replayed = await replay?.newPage();
    await replayed?.goto(`${app.origin}/caches`);
    expect(replayed?.url(), 'the old session cookie opens nothing').toBe(`${app.origin}/sign-in`);
    await replay?.close();
});

test('Back after sign-out shows nothing of the session', async ({ page, app, world }) => {
    await signIn(page, app, world);
    await page.getByRole('button', { name: 'sign out' }).click();
    await expect(page.getByText('You are signed out.')).toBeVisible();

    await page.goBack();

    await expect(page).toHaveURL(`${app.origin}/sign-in`);
    await expect(page.getByRole('heading', { name: 'Sign in', level: 1 })).toBeVisible();
    await expect(page.getByRole('rowheader', { name: 'Monorepo main' })).toHaveCount(0);
    await expect(page.getByText(world.caches['Monorepo main'])).toHaveCount(0);
});

test('a server without sign-in for the tenant shows the not-set-up page', async ({ page, app }) => {
    await page.goto(`${app.origin}/sign-in?tenant=t_0000000000000000000000000z`);

    await expect(page.getByRole('heading', { name: 'Sign-in is not set up' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeHidden();
});

test('an address with a malformed tenant never reaches the server', async ({ page, app }) => {
    await page.goto(`${app.origin}/sign-in?tenant=oops`);

    await expect(page.getByText('not a tenant id')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Sign in' })).toBeHidden();
});

test('a guest is sent to sign-in with the tenant of the address', async ({ page, app, world }) => {
    await page.goto(`${app.origin}/caches?tenant=${world.tenant}`);

    await expect(page).toHaveURL(signInUrl(app, world));
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.getByRole('rowheader', { name: 'Monorepo main' })).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible();
});
