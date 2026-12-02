import type { Page, Route } from '@playwright/test';
import type { RunningApp } from './support/app';
import { expect, policyTest as test } from './support/fixtures';
import { newSubject } from './support/members';
import { ADD, cachePage, joinPanel, makeOwner, newOwnedCache, requestRow, unlock, watchChanges } from './support/owner';
import type { World } from './support/world';

const MESSAGE = '#join-requests-message';
const JWT = /eyJ[\w-]+\.[\w-]+\.[\w-]*/u;

interface Unlocked {
    readonly cache: string;
    readonly passphrase: string;
    readonly watch: ReturnType<typeof watchChanges>;
}

/**
 * A cache whose first owner the browser made, with join requests filed by `join` before the
 * owner unlocks the vault again on a fresh page.
 */
async function unlockedOwner(
    page: Page,
    app: RunningApp,
    world: World,
    join: (cache: string) => Promise<void>,
    beforeUnlock: () => Promise<void> = async () => {},
): Promise<Unlocked> {
    const { cache } = await newOwnedCache(page, app, world);
    const passphrase = await makeOwner(page, app, cache);
    await join(cache);
    await beforeUnlock();
    await page.goto(cachePage(app, cache));
    const watch = watchChanges(page, cache);
    await unlock(page, passphrase);
    return { cache, passphrase, watch };
}

function changesOf(watch: Unlocked['watch']): string[] {
    return watch.changes.map((change) => change.replace(/j_\w+/u, '<id>'));
}

function bodyOf(watch: Unlocked['watch'], method: string, path: string): unknown[] {
    return watch.requests
        .filter((request) => request.method() === method && new URL(request.url()).pathname.endsWith(path))
        .map((request) => JSON.parse(request.postData() ?? 'null') as unknown);
}

for (const role of ['reader', 'developer']) {
    test(`a verified request is added as ${role}, then marked, then the vault is saved`, async ({
        page,
        app,
        world,
    }) => {
        const dave = newSubject();
        const { cache, passphrase, watch } = await unlockedOwner(page, app, world, async (cache) => {
            await world.fileJoinRequest(dave, cache);
        });
        const row = requestRow(page, dave);
        await expect(row).toContainText('verified');
        await expect(page.getByTestId('approve-command')).toHaveCount(0);
        await expect(page.getByTestId('pending-badge')).toHaveText('1 pending');
        if (role !== 'reader') {
            await row.getByLabel(`Role for ${dave}`).selectOption(role);
        }

        await page.getByRole('button', { name: ADD }).click();
        await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);

        expect(changesOf(watch), 'roster first, then the marks, then the vault').toEqual([
            'PUT roster',
            'POST join-requests/<id>/state',
            'PUT vault',
        ]);
        const roster = await world.roster(cache);
        expect(roster.version).toBe(2);
        expect(roster.members).toEqual([
            { label: 'owner', role: 'owner' },
            { label: dave, role },
        ]);
        const put = watch.requests.find((request) => request.method() === 'PUT' && request.url().endsWith('/roster'));
        expect(put?.headers()['if-match']).toBe('"v1"');
        expect(bodyOf(watch, 'POST', '/state')).toEqual([{ state: 'approved' }]);
        const [stored] = bodyOf(watch, 'PUT', '/vault') as { version: number; vault: string }[];
        expect(stored?.version, 'the next vault version').toBe(2);
        expect((await world.openVault(stored?.vault ?? '', passphrase)).high_water, 'the mark is raised').toBe(2);
        await expect(joinPanel(page)).toContainText('No join request is waiting.');
        await expect(page.getByTestId('pending-badge')).toHaveCount(0);
    });
}

test('a token signed by another key or bound to another device is rejected and never added', async ({
    page,
    app,
    world,
}) => {
    const [mallory, eve, dave] = [newSubject(), newSubject(), newSubject()];
    const { cache, watch } = await unlockedOwner(page, app, world, async (cache) => {
        const forged = await world.fileJoinRequest(mallory, cache);
        await world.tamperJoinRequest(forged, 'forged-signature', mallory, cache);
        const rebound = await world.fileJoinRequest(eve, cache);
        await world.tamperJoinRequest(rebound, 'other-device', eve, cache);
        await world.fileJoinRequest(dave, cache);
    });

    await expect(requestRow(page, mallory)).toContainText('rejected:');
    await expect(requestRow(page, eve)).toContainText('rejected:');
    await expect(requestRow(page, dave)).toContainText('verified');
    await expect(requestRow(page, mallory).getByRole('combobox')).toHaveCount(0);

    await page.getByRole('button', { name: ADD }).click();
    await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);

    const labels = (await world.roster(cache)).members.map((member) => member.label);
    expect(labels).toEqual(['owner', dave]);
    const marks = bodyOf(watch, 'POST', '/state') as { state: string }[];
    expect(marks.map((mark) => mark.state).sort()).toEqual(['approved', 'rejected', 'rejected']);
});

test('when no request verifies there is nothing to add and nothing is sent', async ({ page, app, world }) => {
    const mallory = newSubject();
    const { watch } = await unlockedOwner(page, app, world, async (cache) => {
        const forged = await world.fileJoinRequest(mallory, cache);
        await world.tamperJoinRequest(forged, 'forged-signature', mallory, cache);
    });

    await expect(requestRow(page, mallory)).toContainText('rejected:');
    await expect(page.getByRole('button', { name: ADD })).toBeDisabled();
    expect(watch.changes).toEqual([]);
});

test('a roster swapped for a stranger’s is refused when the panel loads', async ({ page, app, world }) => {
    const { watch } = await unlockedOwner(page, app, world, async (cache) => {
        await world.fileJoinRequest(newSubject(), cache);
        await world.swapRoster(cache);
    });

    await expect(joinPanel(page).locator('[data-state=refused]')).toContainText("not signed by this cache's owner key");
    await expect(page.getByRole('button', { name: ADD })).toHaveCount(0);
    expect(watch.changes).toEqual([]);
});

test('a roster swapped after the page showed the requests is refused, and no PUT is sent', async ({
    page,
    app,
    world,
}) => {
    const dave = newSubject();
    const { cache, watch } = await unlockedOwner(page, app, world, async (cache) => {
        await world.fileJoinRequest(dave, cache);
    });
    await expect(requestRow(page, dave)).toContainText('verified');
    await world.swapRoster(cache);

    await page.getByRole('button', { name: ADD }).click();

    await expect(page.locator(MESSAGE)).toContainText("not signed by this cache's owner key");
    expect(watch.changes).toEqual([]);
});

test('neither the passphrase nor the identity is in any request', async ({ page, app, world }) => {
    const seen: string[] = [];
    page.context().on('request', (request) => {
        seen.push(JSON.stringify({ url: request.url(), headers: request.headers(), body: request.postData() }));
    });
    const dave = newSubject();
    const { passphrase } = await unlockedOwner(page, app, world, async (cache) => {
        await world.fileJoinRequest(dave, cache);
    });
    await page.getByRole('button', { name: ADD }).click();
    await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);

    expect(seen.length, 'the page made requests').toBeGreaterThan(10);
    const secrets = [passphrase, Buffer.from(passphrase).toString('base64')];
    for (const text of seen) {
        for (const secret of secrets) {
            expect(text).not.toContain(secret);
        }
        expect(text.toLowerCase()).not.toContain('oxabl-cache-identity-');
    }
    expect(seen.some((text) => text.includes('/owner/vault'))).toBe(true);
});

test('the page holds no ID token while the owner module checks the join requests', async ({ page, app, world }) => {
    const dave = newSubject();
    await unlockedOwner(page, app, world, async (cache) => {
        await world.fileJoinRequest(dave, cache);
    });
    await expect(requestRow(page, dave)).toContainText('verified');

    expect(await page.content(), 'no ID token in the document').not.toMatch(JWT);
    const props = await page.evaluate(() => document.querySelector('script[type="application/json"]')?.textContent);
    expect(props ?? '', 'no ID token in the page props').not.toMatch(JWT);
});

/** Answers the first `misses` roster publications with `status`, as when another owner published first. */
async function staleRoster(page: Page, status: number, misses: number): Promise<void> {
    let left = misses;
    await page.context().route('**/caches/*/owner/roster', async (route: Route) => {
        if (route.request().method() === 'PUT' && left > 0) {
            left -= 1;
            await route.fulfill({ status, json: { message: 'the roster moved on' } });
            return;
        }
        await route.continue();
    });
}

for (const status of [409, 412]) {
    test(`a stale roster (${String(status)}) runs the pass once more, and a second miss stops`, async ({
        page,
        app,
        world,
    }) => {
        const dave = newSubject();
        const { watch } = await unlockedOwner(page, app, world, async (cache) => {
            await world.fileJoinRequest(dave, cache);
        });
        await expect(requestRow(page, dave)).toContainText('verified');
        await staleRoster(page, status, 1);

        await page.getByRole('button', { name: ADD }).click();
        await expect(page.locator(MESSAGE)).toContainText(`Added ${dave}`);
        expect(changesOf(watch)).toEqual(['PUT roster', 'PUT roster', 'POST join-requests/<id>/state', 'PUT vault']);
    });

    test(`two stale answers (${String(status)}) stop with a message and add no one`, async ({ page, app, world }) => {
        const dave = newSubject();
        const { cache, watch } = await unlockedOwner(page, app, world, async (cache) => {
            await world.fileJoinRequest(dave, cache);
        });
        await expect(requestRow(page, dave)).toContainText('verified');
        await staleRoster(page, status, 2);

        await page.getByRole('button', { name: ADD }).click();
        await expect(page.locator(MESSAGE)).toContainText('published a roster twice');
        expect(changesOf(watch)).toEqual(['PUT roster', 'PUT roster']);
        expect((await world.roster(cache)).version).toBe(1);
        await expect(page.getByRole('button', { name: ADD })).toBeEnabled();
    });
}

/** Serves an issuer discovery document with `change` applied, as an issuer that lies would. */
async function changedDiscovery(page: Page, world: World, change: (document: Record<string, unknown>) => void) {
    const document: Record<string, unknown> = {
        issuer: world.idp.issuer,
        jwks_uri: `${world.idp.issuer}/keys`,
    };
    change(document);
    await page.context().route(`${world.idp.issuer}/.well-known/openid-configuration`, async (route) => {
        await route.fulfill({ json: document, headers: { 'access-control-allow-origin': '*' } });
    });
}

test('a discovery document that names another issuer is not trusted', async ({ page, app, world }) => {
    const issuerCalls: string[] = [];
    page.context().on('request', (request) => {
        if (request.url().startsWith(world.idp.issuer)) {
            issuerCalls.push(new URL(request.url()).pathname);
        }
    });
    const dave = newSubject();
    const { watch } = await unlockedOwner(
        page,
        app,
        world,
        async (cache) => {
            await world.fileJoinRequest(dave, cache);
        },
        async () => {
            issuerCalls.length = 0;
            await changedDiscovery(page, world, (document) => {
                document['issuer'] = 'https://other.example.test';
            });
        },
    );

    await expect(joinPanel(page)).toContainText('names another issuer than the vault pins');
    await expect(requestRow(page, dave)).toContainText('not checked');
    await expect(page.getByRole('button', { name: ADD })).toBeDisabled();
    expect(issuerCalls, 'the key set is not read').toEqual(['/people/.well-known/openid-configuration']);
    expect(watch.changes).toEqual([]);
});

test('a key address that is not https is not followed', async ({ page, app, world }) => {
    const dave = newSubject();
    const { watch } = await unlockedOwner(
        page,
        app,
        world,
        async (cache) => {
            await world.fileJoinRequest(dave, cache);
        },
        async () =>
            changedDiscovery(page, world, (document) => {
                document['jwks_uri'] = String(document['jwks_uri']).replace('https:', 'http:');
            }),
    );

    await expect(joinPanel(page)).toContainText('key address is not https');
    await expect(page.getByRole('button', { name: ADD })).toBeDisabled();
    expect(watch.changes).toEqual([]);
});

test('a key set on an origin the page may not reach fails closed with a clear message', async ({
    page,
    app,
    world,
}) => {
    const dave = newSubject();
    const { watch } = await unlockedOwner(
        page,
        app,
        world,
        async (cache) => {
            await world.fileJoinRequest(dave, cache);
        },
        async () =>
            changedDiscovery(page, world, (document) => {
                document['jwks_uri'] = 'https://keys.elsewhere.test/people/keys';
            }),
    );

    await expect(joinPanel(page)).toContainText('This page may not reach https://keys.elsewhere.test');
    await expect(requestRow(page, dave)).toContainText('not checked');
    await expect(page.getByRole('button', { name: ADD })).toBeDisabled();
    expect(watch.changes).toEqual([]);
});
