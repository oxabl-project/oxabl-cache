import type { Page } from '@playwright/test';
import { expect, policyTest as test } from './support/fixtures';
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
    await unlock(page, passphrase);

    await expect(ownerPanel(page).locator('[data-state=pins-differ]')).toBeVisible();
    await expect(joinPanel(page).locator('[data-state=refused]')).toContainText('no longer matches');
    await expect(page.getByRole('button', { name: ADD })).toHaveCount(0);
    await expect(page.getByTestId('pinned-client-id')).toHaveText(world.defaultClientId);
    expect(await ownerPanelsText(page), 'the server’s new client id is never shown').not.toContain(GUID);
    expect(watch.changes).toEqual([]);

    const field = page.getByLabel('Client id from the identity provider');
    await field.fill(OTHER_GUID);
    await expect(ownerPanel(page).locator('[data-state=still-differs]')).toBeVisible();
    expect(await ownerPanelsText(page)).not.toContain(GUID);
    await field.fill(GUID);
    await expect(ownerPanel(page).locator('[data-state=still-differs]')).toHaveCount(0);
    await ownerPanel(page).getByRole('button', { name: 'Re-pin the vault' }).click();

    await expect(ownerPanel(page)).toContainText('The vault is re-pinned');
    await expect(page.getByTestId('pinned-client-id')).toHaveText(GUID);
    const [stored] = watch.requests
        .filter((request) => request.method() === 'PUT' && request.url().endsWith('/vault'))
        .map((request) => JSON.parse(request.postData() ?? '{}') as { version: number; vault: string });
    expect(stored?.version).toBe(2);
    expect((await world.openVault(stored?.vault ?? '', passphrase)).client_id).toBe(GUID);
    await expect(requestRow(page, dave)).toContainText('verified');
    await page.getByRole('button', { name: ADD }).click();
    await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);
});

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
    const file = (target: string): string =>
        [
            `server = "${world.server}"`,
            `tenant = "${world.tenant}"`,
            `cache = "${target}"`,
            'owner_keys = ["ed25519:AAAA"]',
            '',
            '[login]',
            `issuer = "${world.idp.issuer}"`,
            `client_id = "${GUID}"`,
        ].join('\n');
    const pasted = page.getByLabel("Or the repository's cache.toml");

    await pasted.fill(file(world.caches['Docs site']));
    await expect(ownerPanel(page)).toContainText('names another tenant or cache than the vault');
    await expect(ownerPanel(page).getByRole('button', { name: 'Re-pin the vault' })).toBeDisabled();
    await pasted.fill(file(cache));
    await ownerPanel(page).getByRole('button', { name: 'Re-pin the vault' }).click();

    await expect(page.getByTestId('pinned-client-id')).toHaveText(GUID);
    await expect(ownerPanel(page).locator('[data-state=pins-differ]')).toHaveCount(0);
    await expect(joinPanel(page)).toContainText('No join request is waiting.');
});
