import { randomUUID } from 'node:crypto';
import type { Page } from '@playwright/test';
import { expect, policyTest as test } from './support/fixtures';
import { signIn, signInAsAdmin } from './support/flows';

const SETTINGS = '/settings/sign-in';

/** Every request the browser sent to `origin`, as `METHOD path`. */
function watchRequests(page: Page, origin: string): string[] {
    const seen: string[] = [];
    page.on('request', (request) => {
        if (request.url().startsWith(origin)) {
            seen.push(`${request.method()} ${request.url().slice(origin.length)}`);
        }
    });
    return seen;
}

test('a tenant admin sets a new pair through a check, then a member signs in with it', async ({ page, app, world }) => {
    const subject = await signInAsAdmin(page, app, world);
    const clientId = randomUUID();
    await world.idp.signInWith('echo', subject, clientId);
    const tokenRequests = watchRequests(page, world.idp.tokenOrigin);

    await page.getByRole('link', { name: 'Sign-in settings' }).click();
    await expect(page.getByRole('heading', { name: 'Sign-in settings', level: 1 })).toBeVisible();
    await expect(page.getByText(world.defaultClientId)).toBeVisible();
    await page.getByLabel('Issuer', { exact: true }).first().selectOption(world.idp.issuer);
    await page.getByRole('textbox', { name: 'Client id' }).fill(clientId);
    await page.getByRole('button', { name: 'Check this pair' }).click();

    await expect(page.getByRole('heading', { name: 'Confirm the new sign-in pair' })).toBeVisible();
    await expect(page).toHaveURL(`${app.origin}${SETTINGS}`);
    const confirmation = page.getByRole('region', { name: 'Confirm the new sign-in pair' });
    // The provider names the person by the subject (`preferred_username`): it shows as name and as subject.
    await expect(confirmation.getByText(subject, { exact: true })).toHaveCount(2);
    await expect(confirmation.getByRole('code').filter({ hasText: subject })).toBeVisible();
    await expect(confirmation.getByText('ada@example.com')).toBeVisible();
    await expect(confirmation.getByText(clientId)).toBeVisible();
    const check = (await world.idp.authorizations()).at(-1);
    expect(check?.get('client_id')).toBe(clientId);
    expect(check?.get('prompt')).toBe('login');
    expect(check?.get('redirect_uri')).toBe(`${app.origin}/sign-in/callback`);
    expect(tokenRequests, 'the code went to the token endpoint on its second origin').toEqual(['POST /people/token']);
    expect(await page.content(), 'no ID token in the page').not.toMatch(/eyJ[\w-]+\.eyJ/u);

    await page.getByRole('button', { name: 'Use this pair' }).click();

    await expect(
        page.getByText(`People now sign in with ${world.idp.issuer} and the client id ${clientId}.`),
    ).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Confirm the new sign-in pair' })).toHaveCount(0);
    const pair = page.getByRole('region', { name: 'Sign-in issuer and client id' });
    await expect(pair.getByText(clientId)).toBeVisible();
    const stored = await page.evaluate(() =>
        Object.keys(window.sessionStorage).filter((key) => !['oxabl-cache.theme', 'historyKey'].includes(key)),
    );
    expect(stored, 'the check left nothing in sessionStorage').toEqual([]);

    // The admin is still signed in as before: the check never became a session.
    await page.goto(`${app.origin}/caches`);
    await expect(page.getByRole('link', { name: 'Sign-in settings' })).toBeVisible();

    const member = await page.context().browser()?.newContext({ ignoreHTTPSErrors: true });
    const memberPage = await member?.newPage();
    if (memberPage === undefined) {
        throw new Error('no second browser context');
    }
    await world.idp.signInWith('echo', 'ada', clientId);
    await signIn(memberPage, app, world);
    const signedIn = (await world.idp.authorizations()).at(-1);
    expect(signedIn?.get('client_id')).toBe(clientId);
    expect(signedIn?.has('prompt'), 'a member sign-in does not force a new login').toBe(false);
    await member?.close();
});

test("a check of a pair on another issuer sends its code to that issuer's token endpoint on a second origin", async ({
    page,
    app,
    world,
}) => {
    const subject = await signInAsAdmin(page, app, world);
    await world.registerSecondIssuer();
    const clientId = randomUUID();
    await world.idp.signInWith('echo', subject, clientId, 'second');
    const tokenRequests = watchRequests(page, world.idp.tokenOrigin);
    await page.goto(`${app.origin}${SETTINGS}`);

    await page.getByLabel('Issuer', { exact: true }).first().selectOption(world.idp.secondIssuer);
    await page.getByRole('textbox', { name: 'Client id' }).fill(clientId);
    await page.getByRole('button', { name: 'Check this pair' }).click();

    await expect(page.getByRole('heading', { name: 'Confirm the new sign-in pair' })).toBeVisible();
    const check = (await world.idp.authorizations('second')).at(-1);
    expect(check?.get('client_id')).toBe(clientId);
    expect(tokenRequests, "the code went to the second issuer's token endpoint on its own origin").toEqual([
        'POST /staff/token',
    ]);

    await page.getByRole('button', { name: 'Use this pair' }).click();

    await expect(
        page.getByText(`People now sign in with ${world.idp.secondIssuer} and the client id ${clientId}.`),
    ).toBeVisible();
});

test('a check whose nonce does not match is refused and sets nothing', async ({ page, app, world }) => {
    const subject = await signInAsAdmin(page, app, world);
    const clientId = randomUUID();
    await world.idp.signInWith('wrong', subject, clientId);
    await page.goto(`${app.origin}${SETTINGS}`);

    await page.getByRole('textbox', { name: 'Client id' }).fill(clientId);
    await page.getByRole('button', { name: 'Check this pair' }).click();

    await expect(page.getByText("does not match this tab's check (nonce)")).toBeVisible();
    await page.getByRole('link', { name: 'Start again' }).click();
    await expect(page.getByText(world.defaultClientId)).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Confirm the new sign-in pair' })).toHaveCount(0);
});

test('an admin adds an access policy and deletes it', async ({ page, app, world }) => {
    await signInAsAdmin(page, app, world);
    await page.goto(`${app.origin}${SETTINGS}`);
    const name = `builders-${randomUUID().slice(0, 8)}`;

    await page.getByRole('textbox', { name: 'Name' }).fill(name);
    await page.getByRole('textbox', { name: 'Value' }).fill('/oxabl-builders');
    await page.getByRole('checkbox', { name: 'read on Docs site' }).check();
    await page.getByRole('checkbox', { name: 'also write:personal on Docs site' }).check();
    await page.getByRole('button', { name: 'Add policy' }).click();

    await expect(page.getByText(`The policy ${name} is saved.`)).toBeVisible();
    const row = page.getByRole('row', { name: new RegExp(name, 'u') });
    await expect(row.getByText('read, write:personal on Docs site')).toBeVisible();
    expect(await page.content(), 'the value is never shown').not.toContain('/oxabl-builders');

    await page.getByRole('button', { name: `Delete policy ${name}` }).click();

    await expect(page.getByText(`The policy ${name} is deleted.`)).toBeVisible();
    await expect(page.getByRole('row', { name: new RegExp(name, 'u') })).toHaveCount(0);
});

test('a member who is not a tenant admin is told so on the settings page', async ({ page, app, world }) => {
    await signIn(page, app, world);
    await expect(page.getByRole('link', { name: 'Sign-in settings' })).toHaveCount(0);

    const response = await page.goto(`${app.origin}${SETTINGS}`);

    expect(response?.status()).toBe(200);
    await expect(page.getByRole('heading', { name: 'Sign-in settings', level: 1 })).toBeVisible();
    await expect(page.getByText('Your cache session is not one')).toBeVisible();
    await expect(page.getByText('This needs a tenant admin. Your account is not one.')).toHaveCount(0);
});

test('a tenant admin names a client for the CLI, which waits for a sign-in, and clears it', async ({
    page,
    app,
    world,
}) => {
    await signInAsAdmin(page, app, world);
    const clientId = `native-${randomUUID()}`;
    const secret = `fake-settings-client-secret-${randomUUID()}`;
    const bodies: string[] = [];
    page.on('response', (response) => {
        if (response.url().startsWith(app.origin) && !response.url().includes('/build/')) {
            void response
                .text()
                .then((text) => bodies.push(text))
                .catch(() => undefined);
        }
    });
    await page.getByRole('link', { name: 'Sign-in settings' }).click();
    const flows = page.getByRole('region', { name: 'Clients of the CLI' });
    const device = flows.getByRole('group', { name: 'CLI sign-in client (device grant)' });
    await expect(device.locator('[data-flow-state=active]')).toBeVisible();
    await expect(flows, 'how a pending id is proven').toContainText(
        'oxabl-cache tenant sign-in client set --flow device|loopback --client-id <id>',
    );
    await expect(flows).toContainText('within 24 hours proves it');

    await device.getByRole('textbox', { name: 'Id of the device client' }).fill(clientId);
    await device.getByLabel('Client secret, optional').fill(secret);
    await device.getByRole('button', { name: 'Save the device client' }).click();

    await expect(page.getByText(`The CLI sign-in (device) client id ${clientId} waits for your first`)).toBeVisible();
    await expect(device.getByText(clientId, { exact: true })).toBeVisible();
    await expect(device.locator('[data-flow-state=pending]')).toContainText('until');
    await expect(device.getByText('set (never shown)')).toBeVisible();
    const config = (await world.loginConfig(world.tenant)) as {
        clients: Record<string, { client_id: string; client_secret?: string }>;
    };
    expect(config.clients['device']).toEqual({ client_id: clientId, state: 'pending', client_secret: secret });

    await device.getByRole('button', { name: 'Use the sign-in client id' }).click();

    await expect(page.getByText('The CLI sign-in (device) client id is cleared')).toBeVisible();
    await expect(device.locator('[data-flow-state=active]')).toBeVisible();
    await expect(device.getByText(clientId)).toHaveCount(0);
    expect(secret.length).toBeGreaterThanOrEqual(20);
    expect(bodies.length).toBeGreaterThan(0);
    for (const body of bodies) {
        expect(body.includes(secret), 'the secret in a response').toBe(false);
    }
    expect(app.log().includes(secret), 'the secret in the app log').toBe(false);
});
