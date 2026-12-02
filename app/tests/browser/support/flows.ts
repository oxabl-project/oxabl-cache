import { expect, type Page } from '@playwright/test';
import type { RunningApp } from './app';

/** Signs the seeded member in on the caches page and waits until the list shows. */
export async function signIn(page: Page, app: RunningApp): Promise<void> {
    await page.goto(`${app.origin}/caches`);
    await page.getByRole('textbox', { name: 'Token' }).fill(app.seeded.reader);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.getByRole('heading', { name: 'erp' })).toBeVisible();
}
