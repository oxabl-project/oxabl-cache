import { randomUUID } from 'node:crypto';
import { expect, type Page } from '@playwright/test';
import { PASSWORD, verifiedAccount } from './accounts';
import type { RunningApp } from './app';
import { authenticatorOf, giveCode } from './two_factor';
import { newOrganization } from './organizations';
import type { World } from './world';

/**
 * Confirms the logged-in account's password, as the wizard asks first, and the code of its authenticator
 * when the account turned two-factor sign-in on in this page.
 */
export async function confirmPassword(page: Page, app: RunningApp): Promise<void> {
    await page.goto(`${app.origin}/confirm-password`);
    await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
    await page.getByRole('button', { name: 'Confirm' }).click();
    await expect(page).not.toHaveURL(`${app.origin}/confirm-password`);
    const authenticator = authenticatorOf(page);
    if (authenticator !== undefined) {
        await expect(page).toHaveURL(`${app.origin}/confirm-password/two-factor`);
        await giveCode(page, authenticator);
        await expect(page).not.toHaveURL(`${app.origin}/confirm-password/two-factor`);
    }
}

/** A new account with a new organization, recently confirmed, on the wizard's first step. Returns the organization's id. */
export async function openWizard(page: Page, app: RunningApp, email?: string): Promise<string> {
    await verifiedAccount(page, app, email);
    const id = await newOrganization(page, app, 'Wizard Works');
    await confirmPassword(page, app);
    await page.goto(`${app.origin}/orgs/${id}/identity-provider`);
    await expect(page.getByRole('heading', { name: 'Identity provider', level: 1 })).toBeVisible();
    return id;
}

/** Names the world's issuer and a new client id, and waits for the test step. Returns the client id. */
export async function namePair(page: Page, world: World): Promise<string> {
    const clientId = `wizard-${randomUUID()}`;
    await page.getByLabel('Issuer', { exact: true }).fill(world.idp.issuer);
    await page.getByLabel('Client id', { exact: true }).fill(clientId);
    await page.getByRole('button', { name: 'Continue to the test sign-in' }).click();
    await expect(page.locator('[data-state=test]')).toBeVisible();
    return clientId;
}

/** Runs the test sign-in as `subject` and waits for the preview. */
export async function testSignIn(page: Page, world: World, clientId: string, subject: string): Promise<void> {
    await world.idp.signInWith('echo', subject, clientId);
    await page.getByRole('button', { name: 'Sign in with the identity provider' }).click();
    await expect(page.locator('[data-state=preview]')).toBeVisible();
}

/** A new account with a new organization whose tenant the wizard created. Returns the organization's id. */
export async function organizationWithTenant(
    page: Page,
    app: RunningApp,
    world: World,
    email?: string,
): Promise<string> {
    const id = await openWizard(page, app, email);
    await testSignIn(page, world, await namePair(page, world), `owner-${randomUUID()}`);
    await page.getByRole('button', { name: 'Create the tenant' }).click();
    await expect(page.locator('[data-state=done]')).toBeVisible();
    return id;
}
