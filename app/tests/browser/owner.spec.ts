import { expect, policyTest as test } from './support/fixtures';
import { panel } from './support/flows';
import { newSubject } from './support/members';
import {
    ADD,
    cachePage,
    joinPanel,
    makeOwner,
    newCacheOwnedBy,
    newOwnedCache,
    ownerPanel,
    storageText,
    unlock,
    watchChanges,
} from './support/owner';

const PASSPHRASE = 'world-sealed-vault-passphrase-for-tests';

test('a tenant admin makes the first owner: the passphrase shows once, and the vault pins the sign-in', async ({
    page,
    app,
    world,
}) => {
    const { cache } = await newOwnedCache(page, app, world);
    const watch = watchChanges(page, cache);
    await page.goto(cachePage(app, cache));
    const owner = ownerPanel(page);
    await expect(owner.locator('[data-state=create]')).toContainText(world.idp.issuer);
    await expect(owner.locator('[data-state=create]')).toContainText(world.defaultClientId);

    const passphrase = await makeOwner(page, app, cache);

    expect(watch.changes, 'the vault first, then the key, then the first roster').toEqual([
        'PUT vault',
        'POST owner-keys',
        'PUT roster',
    ]);
    const roster = await world.roster(cache);
    expect(roster.version).toBe(1);
    expect(roster.members).toEqual([{ label: 'owner', role: 'owner' }]);
    const stored = watch.requests.find((request) => request.method() === 'PUT' && request.url().endsWith('/vault'));
    const body = JSON.parse(stored?.postData() ?? '{}') as { version: number; vault: string };
    expect(body.version).toBe(1);
    const opened = await world.openVault(body.vault, passphrase);
    expect(opened).toEqual({ high_water: 1, client_id: world.defaultClientId });
    await expect(page.getByTestId('pinned-client-id')).toHaveText(world.defaultClientId);
    const signingKey = (await page.getByTestId('owner-signing-key').textContent()) ?? '';
    expect(signingKey).toMatch(/^[0-9a-f]{64}$/u);
    await expect(page.getByTestId('new-passphrase')).toHaveCount(0);
    await expect(page.locator('body')).not.toContainText(passphrase);
    for (const request of watch.requests) {
        expect(request.postData() ?? '').not.toContain(passphrase);
    }

    await page.reload();
    await expect(panel(page, 'Owner public keys')).toContainText(signingKey);
    await expect(owner.locator('[data-state=locked]')).toContainText('version 1');
});

test('a cache owner who is not a tenant admin cannot make the first owner, and is told who can', async ({
    page,
    app,
    world,
}) => {
    const { cache } = await newCacheOwnedBy(page, app, world);
    await page.goto(cachePage(app, cache));

    const owner = ownerPanel(page);
    await expect(owner.locator('[data-state=no-vault]')).toContainText('A tenant admin makes the first owner');
    await expect(owner.getByRole('button', { name: 'Make the owner key' })).toHaveCount(0);
    await expect(page.getByLabel('Vault passphrase')).toHaveCount(0);
});

test('without a vault for a cache that has a roster, the panel tells the owner to make one with the CLI', async ({
    page,
    app,
    world,
}) => {
    const { cache } = await newCacheOwnedBy(page, app, world);
    await world.seedVersion1Owner(newSubject(), cache, PASSPHRASE);
    await page.goto(cachePage(app, cache));

    const owner = ownerPanel(page);
    await expect(owner).toContainText('has no owner vault for this cache');
    await expect(page.getByTestId('vault-command')).toHaveText('oxabl-cache owner vault');
    await expect(owner).toContainText('password manager');
    await expect(page.getByLabel('Vault passphrase')).toHaveCount(0);
    await expect(joinPanel(page)).not.toContainText(ADD);
});

test('a wrong passphrase unlocks nothing and keeps nothing', async ({ page, app, world }) => {
    const { cache, subject } = await newCacheOwnedBy(page, app, world);
    await world.seedVersion1Owner(subject, cache, PASSPHRASE);
    await page.goto(cachePage(app, cache));
    await expect(ownerPanel(page).locator('[data-state=locked]')).toBeVisible();

    await unlock(page, 'wrong-wrong-wrong-wrong-wrong-wrong');

    await expect(ownerPanel(page).getByRole('alert')).toContainText('The vault did not open');
    await expect(ownerPanel(page).locator('[data-state=locked]')).toBeVisible();
    await expect(ownerPanel(page).locator('[data-state=unlocked]')).toHaveCount(0);
    await expect(page.getByLabel('Vault passphrase')).toHaveValue('');
    await expect(page.getByRole('button', { name: ADD })).toHaveCount(0);
    const stored = await storageText(page);
    expect(stored).not.toContain('wrong-wrong');
});

test('unlocking shows the owner key, its pins and the trust note, and clears the passphrase', async ({
    page,
    app,
    world,
}) => {
    const { cache, subject } = await newCacheOwnedBy(page, app, world);
    await world.seedVersion1Owner(subject, cache, PASSPHRASE);
    await page.goto(cachePage(app, cache));

    await unlock(page, PASSPHRASE);

    const owner = ownerPanel(page);
    await expect(owner.locator('[data-state=unlocked]')).toBeVisible();
    await expect(page.getByTestId('owner-signing-key')).toHaveText(/^[0-9a-f]{64}$/u);
    await expect(owner).toContainText('This vault belongs to this cache.');
    await expect(owner).toContainText('until you lock it or close the tab');
    await expect(owner).toContainText(world.idp.issuer);
    await expect(page.getByLabel('Vault passphrase')).toHaveCount(0);
    await expect(page.locator('body')).not.toContainText(PASSPHRASE);
    const stored = await storageText(page);
    expect(stored).not.toContain(PASSPHRASE);
});

test('a vault for another cache is refused', async ({ page, app, world }) => {
    const { cache, subject } = await newCacheOwnedBy(page, app, world);
    await world.seedVersion1Owner(newSubject(), cache, PASSPHRASE);
    await world.storeVaultOfAnotherCache(subject, cache, PASSPHRASE);
    const watch = watchChanges(page, cache);
    await page.goto(cachePage(app, cache));

    await unlock(page, PASSPHRASE);

    await expect(ownerPanel(page).getByRole('alert')).toContainText('belongs to another cache');
    await expect(ownerPanel(page).locator('[data-state=unlocked]')).toHaveCount(0);
    await expect(page.getByRole('button', { name: ADD })).toHaveCount(0);
    expect(watch.changes).toEqual([]);
});

test('lock takes approving away and shows the locked state again', async ({ page, app, world }) => {
    const { cache, subject } = await newCacheOwnedBy(page, app, world);
    await world.seedVersion1Owner(subject, cache, PASSPHRASE);
    await world.fileJoinRequest(newSubject(), cache);
    await page.goto(cachePage(app, cache));
    await expect(page.getByTestId('approve-command')).toBeVisible();
    await unlock(page, PASSPHRASE);
    await expect(page.getByRole('button', { name: ADD })).toBeVisible();
    await expect(page.getByTestId('approve-command')).toHaveCount(0);

    await ownerPanel(page).getByRole('button', { name: 'Lock', exact: true }).click();

    await expect(ownerPanel(page).locator('[data-state=locked]')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Lock', exact: true })).toHaveCount(0);
    await expect(page.getByTestId('approve-command')).toBeVisible();
    await expect(page.getByRole('button', { name: ADD })).toHaveCount(0);
    await expect(page.getByLabel('Vault passphrase')).toBeVisible();
});

test('when the key cannot be registered, the owner still keeps the passphrase of the stored vault', async ({
    page,
    app,
    world,
}) => {
    const { cache } = await newOwnedCache(page, app, world);
    await page.context().route('**/owner/owner-keys', async (route) => {
        await route.fulfill({ status: 403, json: { message: 'missing scope' } });
    });
    const watch = watchChanges(page, cache);
    await page.goto(cachePage(app, cache));

    await ownerPanel(page).getByRole('button', { name: 'Make the owner key' }).click();

    await expect(ownerPanel(page).getByRole('alert')).toContainText(
        'The vault is stored, but the owner key could not be registered: missing scope',
    );
    await expect(page.getByTestId('new-passphrase')).toHaveText(/^\w+(-\w+){5}$/u);
    expect(watch.changes, 'no roster is published').toEqual(['PUT vault', 'POST owner-keys']);
    expect((await world.roster(cache).catch(() => null))?.version ?? 0).toBe(0);
});
