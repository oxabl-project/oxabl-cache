import type { Locator, Page } from '@playwright/test';
import { expect, policyTest } from './support/fixtures';
import { signIn } from './support/flows';

const THEME_KEY = 'oxabl-cache.theme';

async function isDark(page: Page): Promise<boolean> {
    return page.evaluate(() => document.documentElement.classList.contains('dark'));
}

/** The paper colour as the browser resolves it, which differs between the two themes. */
async function paper(page: Page): Promise<string> {
    return page.evaluate(() => getComputedStyle(document.body).backgroundColor);
}

async function storedTheme(page: Page): Promise<string | null> {
    return page.evaluate((key) => window.sessionStorage.getItem(key), THEME_KEY);
}

function mode(page: Page, name: 'Auto' | 'Light' | 'Dark'): Locator {
    return page.getByRole('radiogroup', { name: 'Colour theme' }).first().getByRole('radio', { name, exact: true });
}

policyTest('Auto follows the system, including a change in the middle of the visit', async ({ page, app }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto(app.origin);
    await expect(mode(page, 'Auto')).toBeChecked();
    expect(await isDark(page)).toBe(true);
    const dark = await paper(page);

    await page.emulateMedia({ colorScheme: 'light' });
    await expect.poll(async () => isDark(page)).toBe(false);
    expect(await paper(page)).not.toBe(dark);
    expect(await storedTheme(page)).toBeNull();
});

policyTest('Light sticks across a reload while the system is dark', async ({ page, app }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto(app.origin);
    await mode(page, 'Light').click();
    expect(await isDark(page)).toBe(false);

    await page.reload();
    expect(await isDark(page)).toBe(false);
    await expect(mode(page, 'Light')).toBeChecked();
    expect(await storedTheme(page)).toBe('light');
});

policyTest(
    'Dark sticks across a reload while the system is light, with no script but the inline one',
    async ({ page, app }) => {
        await page.emulateMedia({ colorScheme: 'light' });
        await page.goto(app.origin);
        await mode(page, 'Dark').click();
        expect(await isDark(page)).toBe(true);
        const dark = await paper(page);

        // The inline script settles the theme before any module runs, so a load that never gets the
        // page's own scripts still has the dark material.
        await page.route('**/build/assets/*.js', async (route) => route.abort());
        await page.reload();
        expect(await isDark(page)).toBe(true);
        expect(await paper(page)).toBe(dark);
        await page.unroute('**/build/assets/*.js');
        await page.reload();
        await expect(mode(page, 'Dark')).toBeChecked();
    },
);

policyTest('Auto hands the choice back to the system', async ({ page, app }) => {
    await page.emulateMedia({ colorScheme: 'light' });
    await page.goto(app.origin);
    await mode(page, 'Dark').click();
    expect(await storedTheme(page)).toBe('dark');

    await mode(page, 'Auto').click();
    expect(await storedTheme(page)).toBeNull();
    expect(await isDark(page)).toBe(false);

    await page.emulateMedia({ colorScheme: 'dark' });
    await expect.poll(async () => isDark(page)).toBe(true);
    await page.reload();
    expect(await isDark(page)).toBe(true);
    await expect(mode(page, 'Auto')).toBeChecked();
});

policyTest('the arrow keys move the choice and the focus together', async ({ page, app }) => {
    await page.emulateMedia({ colorScheme: 'light' });
    await page.goto(app.origin);
    await mode(page, 'Auto').focus();
    await page.keyboard.press('ArrowRight');
    await expect(mode(page, 'Light')).toBeChecked();
    await expect(mode(page, 'Light')).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowLeft');
    await expect(mode(page, 'Dark')).toBeChecked();
    expect(await isDark(page)).toBe(true);
});

policyTest('the choice survives a visit to another page without a reload', async ({ page, app, world }) => {
    await page.emulateMedia({ colorScheme: 'light' });
    await signIn(page, app, world);
    await mode(page, 'Dark').click();

    await page.getByRole('link', { name: 'oxabl cache home' }).click();
    await expect(page.getByRole('heading', { name: 'oxabl-cache' })).toBeVisible();
    expect(await isDark(page)).toBe(true);
    await expect(mode(page, 'Dark')).toBeChecked();
});

policyTest('below 640px the theme control and the links are in the menu panel', async ({ page, app, world }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await signIn(page, app, world);
    await expect(page.getByRole('radiogroup', { name: 'Colour theme' })).toBeHidden();
    await expect(page.getByRole('dialog')).toBeHidden();

    await page.getByRole('button', { name: 'Open menu' }).click();
    const panel = page.getByRole('dialog', { name: 'Site menu' });
    await expect(panel).toBeVisible();
    await expect(panel.getByRole('link', { name: 'caches' })).toBeVisible();
    await expect(panel.getByRole('button', { name: 'sign out' })).toBeVisible();
    await panel.getByRole('radio', { name: 'Dark' }).click();
    expect(await isDark(page)).toBe(true);
    await panel.getByRole('button', { name: 'close', exact: true }).click();
    await expect(page.getByRole('dialog')).toBeHidden();

    await page.setViewportSize({ width: 1280, height: 800 });
    await expect(page.getByRole('button', { name: 'Open menu' })).toBeHidden();
    await expect(mode(page, 'Dark')).toBeChecked();
});

policyTest(
    'the menu panel closes when the viewport grows past 640px, and a link in it closes it',
    async ({ page, app, world }) => {
        await page.setViewportSize({ width: 390, height: 844 });
        await signIn(page, app, world);
        await page.getByRole('button', { name: 'Open menu' }).click();
        await expect(page.getByRole('dialog', { name: 'Site menu' })).toBeVisible();

        await page.setViewportSize({ width: 1280, height: 800 });
        await expect(page.getByRole('dialog')).toBeHidden();

        await page.setViewportSize({ width: 390, height: 844 });
        await page.getByRole('button', { name: 'Open menu' }).click();
        await page.getByRole('dialog', { name: 'Site menu' }).getByRole('link', { name: 'caches' }).click();
        await expect(page.getByRole('dialog')).toBeHidden();
        await expect(page.getByRole('heading', { name: 'Caches', level: 1 })).toBeVisible();
    },
);

policyTest('the menu panel signs the member out', async ({ page, app, world }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await signIn(page, app, world);
    await page.getByRole('button', { name: 'Open menu' }).click();
    await page.getByRole('dialog', { name: 'Site menu' }).getByRole('button', { name: 'sign out' }).click();
    await expect(page.getByText('You are signed out.')).toBeVisible();
    await expect(page.getByRole('dialog')).toBeHidden();
});
