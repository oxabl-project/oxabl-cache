import { randomBytes } from 'node:crypto';
import { expect, type Page } from '@playwright/test';
import type { RunningApp } from './app';
import type { World } from './world';

/** The sign-in page of the world's tenant, as the tenant admin's link names it. */
export function signInUrl(app: RunningApp, world: World): string {
    return `${app.origin}/sign-in?tenant=${world.tenant}`;
}

/**
 * Signs the world's member in through its identity provider and waits for the caches page and its
 * owner module, whose worker the policy fixture checks. The provider signs the member in at once,
 * as a browser that already has its session would.
 */
export async function signIn(page: Page, app: RunningApp, world: World): Promise<void> {
    await page.goto(signInUrl(app, world));
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page).toHaveURL(`${app.origin}/caches`);
    await expect(page.getByRole('heading', { name: 'Caches', level: 1 })).toBeVisible();
    await expect(page.getByRole('rowheader', { name: 'Monorepo main' })).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible();
}

/**
 * Signs a new member in, makes it a tenant admin and signs it in again, so its session holds
 * `tenant:admin`. Returns its subject.
 */
export async function signInAsAdmin(page: Page, app: RunningApp, world: World): Promise<string> {
    const subject = `admin-${randomBytes(6).toString('hex')}`;
    await world.idp.signInWith('echo', subject);
    await signIn(page, app, world);
    await world.grantTenantAdmin(subject);
    await page.getByRole('button', { name: 'sign out' }).click();
    await expect(page.getByText('You are signed out.')).toBeVisible();
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.getByRole('link', { name: 'Sign-in settings' })).toBeVisible();
    return subject;
}
