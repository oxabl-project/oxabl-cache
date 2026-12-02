import type { Page, Request } from '@playwright/test';
import { expect } from './fixtures';
import type { RunningApp } from './app';
import { panel } from './flows';
import { newSubject, signInWith } from './members';
import type { World } from './world';

export const ADD = 'Add to the roster';

/** A cache of its own for one test, and the member who owns it. */
export interface OwnedCache {
    readonly cache: string;
    readonly subject: string;
}

/** The address of the cache page. */
export function cachePage(app: RunningApp, cache: string): string {
    return `${app.origin}/caches/${cache}`;
}

export function ownerPanel(page: Page) {
    return panel(page, 'Owner key');
}

export function joinPanel(page: Page) {
    return panel(page, 'Join requests');
}

/**
 * A new cache with no roster, and a new member signed in as a tenant admin who owns it. The member
 * can make the cache's first owner key in the browser.
 */
export async function newOwnedCache(page: Page, app: RunningApp, world: World): Promise<OwnedCache> {
    const cache = await world.newCache(`Cache ${newSubject()}`);
    const subject = await signInWith(page, app, world, [
        { cache: null, scopes: ['tenant:admin'] },
        { cache, scopes: ['read', 'cache:admin'] },
    ]);
    return { cache, subject };
}

/** A new cache whose owner is a new member signed in as a cache owner only. */
export async function newCacheOwnedBy(page: Page, app: RunningApp, world: World): Promise<OwnedCache> {
    const cache = await world.newCache(`Cache ${newSubject()}`);
    const subject = await signInWith(page, app, world, [{ cache, scopes: ['read', 'cache:admin'] }]);
    return { cache, subject };
}

/** Makes the cache's first owner on its page, keeps the passphrase it shows once, and returns it. */
export async function makeOwner(page: Page, app: RunningApp, cache: string): Promise<string> {
    await page.goto(cachePage(app, cache));
    await ownerPanel(page).getByRole('button', { name: 'Make the owner key' }).click();
    const shown = page.getByTestId('new-passphrase');
    await expect(shown).toBeVisible({ timeout: 30_000 });
    const passphrase = (await shown.textContent()) ?? '';
    // Six words joined by hyphens; a few list words carry a hyphen of their own (felt-tip, t-shirt).
    const pieces = passphrase.split('-');
    expect(
        pieces.every((piece) => /^[a-z]+$/.test(piece)),
        'a passphrase of lowercase words',
    ).toBe(true);
    expect(pieces.length, 'a passphrase of six words').toBeGreaterThanOrEqual(6);
    expect(pieces.length, 'a passphrase of six words').toBeLessThanOrEqual(12);
    await page.getByRole('button', { name: 'I have kept the passphrase' }).click();
    await expect(ownerPanel(page).locator('[data-state=unlocked]')).toBeVisible();
    return passphrase;
}

/** Types the passphrase into the locked owner key panel and unlocks it. */
export async function unlock(page: Page, passphrase: string): Promise<void> {
    await page.getByLabel('Vault passphrase').fill(passphrase);
    await ownerPanel(page).getByRole('button', { name: 'Unlock' }).click();
}

/** Every change the page and its worker sent to the cache's owner routes, in order. */
export function watchChanges(page: Page, cache: string): { readonly changes: string[]; readonly requests: Request[] } {
    const changes: string[] = [];
    const requests: Request[] = [];
    const prefix = `/caches/${cache}/owner/`;
    page.context().on('request', (request) => {
        const url = new URL(request.url());
        if (url.pathname.startsWith(prefix)) {
            requests.push(request);
            if (request.method() !== 'GET') {
                changes.push(`${request.method()} ${url.pathname.slice(prefix.length)}`);
            }
        }
    });
    return { changes, requests };
}

/** The row of a join request in the join requests panel. */
export function requestRow(page: Page, label: string) {
    return joinPanel(page).getByRole('row', { name: new RegExp(label, 'u') });
}

/** Everything the page keeps in session and local storage, as text. */
export async function storageText(page: Page): Promise<string> {
    return page.evaluate(() => JSON.stringify([Object.entries(sessionStorage), Object.entries(localStorage)]));
}
