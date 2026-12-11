import type { Page } from '@playwright/test';
import { expect, policyTest as test } from './support/fixtures';
import { panel } from './support/flows';
import { newSubject, signInWith } from './support/members';
import {
    ADD,
    cachePage,
    joinPanel,
    makeOwner,
    newCacheOwnedBy,
    newOwnedCache,
    ownerPanel,
    requestRow,
    unlock,
    watchChanges,
} from './support/owner';
import type { World } from './support/world';

/** A client id as Entra ID makes one. */
const GUID = '3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f';
const OTHER_GUID = '7b1e9a20-55c3-4d8e-a1f4-0c9d8e7f6a5b';
const PASSPHRASE = 'world-sealed-vault-passphrase-for-tests';
const MESSAGE = '#join-requests-message';

/** Every text the owner sees in the owner panels, the values of their fields included. */
async function ownerPanelsText(page: Page): Promise<string> {
    const panels = [ownerPanel(page), joinPanel(page)];
    const texts = await Promise.all(panels.map(async (section) => section.innerText()));
    const values = await Promise.all(
        panels.map(async (section) =>
            section
                .locator('input, textarea')
                .evaluateAll((fields) =>
                    fields.map((field) => (field as HTMLInputElement | HTMLTextAreaElement).value),
                ),
        ),
    );
    return [...texts, ...values.flat()].join('\n');
}

/** All the text of the document and the value of every field, the owner panels and the rest alike. */
async function documentText(page: Page): Promise<string> {
    return page.evaluate(() => {
        const copy = document.body.cloneNode(true) as HTMLElement;
        copy.querySelectorAll('script, style, template').forEach((node) => node.remove());
        const fields = [...document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')];
        return [document.body.innerText, copy.textContent ?? '', ...fields.map((field) => field.value)].join('\n');
    });
}

const COPY = 'Copy cache.toml';

test('a version 1 vault approves a request for the tenant’s default audience', async ({ page, app, world }) => {
    const { cache, subject } = await newCacheOwnedBy(page, app, world);
    await world.seedVersion1Owner(subject, cache, PASSPHRASE);
    const dave = newSubject();
    await world.fileJoinRequest(dave, cache);
    await page.goto(cachePage(app, cache));

    await unlock(page, PASSPHRASE);

    await expect(page.getByTestId('pinned-client-id')).toHaveText(`oxabl-cache:${world.tenant}`);
    await expect(requestRow(page, dave)).toContainText('verified');
    await page.getByRole('button', { name: ADD }).click();
    await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);
    expect((await world.roster(cache)).members.map((member) => member.label)).toEqual([subject, dave]);
});

test('with a GUID client id, a member joins and the owner approves in the browser', async ({ page, app, world }) => {
    await world.setClientId(GUID);
    const cache = await world.newCache(`Cache ${newSubject()}`);
    await signInWith(
        page,
        app,
        world,
        [
            { cache: null, scopes: ['tenant:admin'] },
            { cache, scopes: ['read', 'cache:admin'] },
        ],
        GUID,
    );
    const passphrase = await makeOwner(page, app, cache);
    await expect(page.getByTestId('pinned-client-id')).toHaveText(GUID);
    const dave = newSubject();
    await world.fileJoinRequest(dave, cache, GUID);
    await page.goto(cachePage(app, cache));

    await unlock(page, passphrase);

    await expect(requestRow(page, dave)).toContainText('verified');
    await page.getByRole('button', { name: ADD }).click();
    await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);
    expect((await world.roster(cache)).members.map((member) => member.label)).toEqual(['owner', dave]);
});

test('after the client id changes, approval fails until the owner re-pins from a typed client id', async ({
    page,
    app,
    world,
}) => {
    const { cache } = await newOwnedCache(page, app, world);
    const passphrase = await makeOwner(page, app, cache);
    await world.setClientId(GUID);
    const dave = newSubject();
    await world.fileJoinRequest(dave, cache, GUID);
    const watch = watchChanges(page, cache);
    await page.goto(cachePage(app, cache));
    await expect(page.getByTestId('cache-toml'), 'a locked vault leaves the file as it is').toContainText(GUID);
    await expect(page.getByRole('button', { name: COPY })).toBeEnabled();
    await unlock(page, passphrase);

    await expect(ownerPanel(page).locator('[data-state=pins-differ]')).toBeVisible();
    await expect(joinPanel(page).locator('[data-state=refused]')).toContainText('no longer matches');
    await expect(page.getByRole('button', { name: ADD })).toHaveCount(0);
    await expect(page.getByTestId('pinned-client-id')).toHaveText(world.defaultClientId);
    expect(await ownerPanelsText(page), 'the server’s new client id is never shown').not.toContain(GUID);
    expect(await documentText(page), 'the server’s new client id is nowhere in the page').not.toContain(GUID);
    const file = panel(page, 'Repository file: .oxabl/cache.toml');
    await expect(file.locator('[data-state=client-id-withheld]')).toContainText('sign-in changed');
    await expect(file.getByTestId('cache-toml')).toContainText(`tenant = "${world.tenant}"`);
    await expect(file.getByTestId('cache-toml')).toContainText(`issuer = "${world.idp.issuer}"`);
    await expect(file.getByRole('button', { name: COPY })).toBeDisabled();
    expect(watch.changes).toEqual([]);

    const field = page.getByLabel('Loopback client id from the identity provider');
    await field.fill(OTHER_GUID);
    await expect(ownerPanel(page).locator('[data-state=still-differs]')).toBeVisible();
    expect(await ownerPanelsText(page)).not.toContain(GUID);
    await field.fill(GUID);
    await expect(ownerPanel(page).locator('[data-state=still-differs]')).toHaveCount(0);
    await ownerPanel(page).getByRole('button', { name: 'Re-pin the vault' }).click();

    await expect(ownerPanel(page)).toContainText('The vault is re-pinned');
    await expect(page.getByTestId('pinned-client-id')).toHaveText(GUID);
    await expect(file.locator('[data-state=client-id-withheld]')).toHaveCount(0);
    await expect(file.getByTestId('cache-toml')).toContainText(`client_id = "${GUID}"`);
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await file.getByRole('button', { name: COPY }).click();
    await expect(page.getByText('Copied.')).toBeVisible();
    expect(await page.evaluate(async () => navigator.clipboard.readText())).toContain(`client_id = "${GUID}"`);
    const [stored] = watch.requests
        .filter((request) => request.method() === 'PUT' && request.url().endsWith('/vault'))
        .map((request) => JSON.parse(request.postData() ?? '{}') as { version: number; vault: string });
    expect(stored?.version).toBe(2);
    expect((await world.openVault(stored?.vault ?? '', passphrase)).client_id).toBe(GUID);
    await expect(requestRow(page, dave)).toContainText('verified');
    await page.getByRole('button', { name: ADD }).click();
    await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);
});

test('the file shows the server’s client id again after the owner locks the vault', async ({ page, app, world }) => {
    const { cache } = await newOwnedCache(page, app, world);
    const passphrase = await makeOwner(page, app, cache);
    await world.setClientId(GUID);
    await page.goto(cachePage(app, cache));
    await unlock(page, passphrase);
    const file = panel(page, 'Repository file: .oxabl/cache.toml');
    await expect(file.locator('[data-state=client-id-withheld]')).toBeVisible();
    expect(await documentText(page)).not.toContain(GUID);

    await ownerPanel(page).getByRole('button', { name: 'Lock' }).click();

    await expect(file.locator('[data-state=client-id-withheld]')).toHaveCount(0);
    await expect(file.getByTestId('cache-toml')).toContainText(`client_id = "${GUID}"`);
    await expect(file.getByRole('button', { name: COPY })).toBeEnabled();
});

/** A `cache.toml` the client reads, for `cache` of the world's tenant, with `client_id` in `[login]`. */
function cacheToml(world: World, cache: string): string {
    return [
        `server = "${world.server}"`,
        `tenant = "${world.tenant}"`,
        `cache = "${cache}"`,
        'owner_keys = ["ed25519:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"]',
        'min_roster_version = 1',
        '',
        '[login]',
        `issuer = "${world.idp.issuer}"`,
        `client_id = "${GUID}"`,
        '',
    ].join('\n');
}

test('the owner re-pins from a pasted cache.toml, and one of another cache is refused', async ({
    page,
    app,
    world,
}) => {
    const { cache } = await newOwnedCache(page, app, world);
    const passphrase = await makeOwner(page, app, cache);
    await world.setClientId(GUID);
    await page.goto(cachePage(app, cache));
    await unlock(page, passphrase);
    await expect(ownerPanel(page).locator('[data-state=pins-differ]')).toBeVisible();
    const pasted = page.getByLabel("Or the repository's cache.toml");

    await pasted.fill(cacheToml(world, world.caches['Docs site']));
    await expect(ownerPanel(page)).toContainText('names another tenant or cache than the vault');
    await expect(ownerPanel(page).getByRole('button', { name: 'Re-pin the vault' })).toBeDisabled();
    await pasted.fill(cacheToml(world, cache));
    await ownerPanel(page).getByRole('button', { name: 'Re-pin the vault' }).click();

    await expect(page.getByTestId('pinned-client-id')).toHaveText(GUID);
    await expect(ownerPanel(page).locator('[data-state=pins-differ]')).toHaveCount(0);
    await expect(joinPanel(page)).toContainText('No join request is waiting.');
});

test('a pasted cache.toml the client refuses is refused with the client’s message and pins nothing', async ({
    page,
    app,
    world,
}) => {
    const { cache } = await newOwnedCache(page, app, world);
    const passphrase = await makeOwner(page, app, cache);
    await world.setClientId(GUID);
    await page.goto(cachePage(app, cache));
    await unlock(page, passphrase);
    const valid = cacheToml(world, cache);
    const withoutLogin = valid.slice(0, valid.indexOf('[login]'));
    const pasted = page.getByLabel("Or the repository's cache.toml");
    const button = ownerPanel(page).getByRole('button', { name: 'Re-pin the vault' });
    const refusals: [string, string][] = [
        [
            `format = 2\n${valid}`,
            '.oxabl/cache.toml has format 2; this client reads format 1 or lower: upgrade to a newer oxabl-cache-client',
        ],
        [
            `${withoutLogin}notes = """\n[login]\nissuer = "${world.idp.issuer}"\nclient_id = "${GUID}"\n"""\n`,
            'unknown key `notes` in the cache configuration',
        ],
        [`${valid}issuer = "https://other.example.com"\n`, 'duplicate key'],
        // The client reads a file without [login]; the form refuses it, as it pins no sign-in.
        [withoutLogin, 'has no [login] issuer'],
    ];

    for (const [file, message] of refusals) {
        await pasted.fill(file);
        await expect(ownerPanel(page).getByRole('alert').filter({ hasText: message })).toBeVisible();
        await expect(button).toBeDisabled();
    }
    await expect(page.getByTestId('pinned-client-id')).toHaveText(world.defaultClientId);
    await expect(ownerPanel(page).locator('[data-state=pins-differ]')).toBeVisible();
});
