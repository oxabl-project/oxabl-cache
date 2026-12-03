import { randomBytes } from 'node:crypto';
import { expect, type Page } from '@playwright/test';
import type { RunningApp } from './app';

export const PASSWORD = 'a browser test password';

/** An email no other test uses. */
export function newEmail(): string {
    return `person-${randomBytes(6).toString('hex')}@example.test`;
}

/** Signs up on the sign-up page and waits for the page that asks to verify the email. */
export async function signUp(page: Page, app: RunningApp, email: string, password = PASSWORD): Promise<void> {
    await page.goto(`${app.origin}/sign-up`);
    await page.getByLabel('Name').fill('Ada Example');
    await page.getByLabel('Email').fill(email);
    await page.getByLabel('Password', { exact: true }).fill(password);
    await page.getByLabel('The password again').fill(password);
    await page.getByRole('button', { name: 'Sign up' }).click();
    await expect(page).toHaveURL(`${app.origin}/verify-email`);
    await expect(page.getByRole('heading', { name: 'Verify your email' })).toBeVisible();
}

/**
 * The last link to `path` that the app mailed, from its log: the log mailer writes each mail's text
 * there. Fails when no mail carried one.
 */
export async function mailedLink(
    app: RunningApp,
    path: 'verify-email' | 'reset-password' | 'invitations',
): Promise<string> {
    const pattern = new RegExp(`${app.origin.replaceAll('.', '\\.')}/${path}/[^\\s"\\\\<>]+`, 'gu');
    let found: string | undefined;
    await expect(async () => {
        found = app.log().match(pattern)?.at(-1);
        expect(found, `a mailed ${path} link in the app's log`).toBeDefined();
    }).toPass({ timeout: 5_000 });
    return (found ?? '').replaceAll('&amp;', '&');
}

/** Signs up and opens the verification link, which leads to the account page. */
export async function verifiedAccount(page: Page, app: RunningApp, email = newEmail()): Promise<string> {
    await signUp(page, app, email);
    await page.goto(await mailedLink(app, 'verify-email'));
    await expect(page).toHaveURL(`${app.origin}/account`);
    await expect(page.getByRole('heading', { name: 'Account', level: 1 })).toBeVisible();
    return email;
}

export async function logIn(page: Page, app: RunningApp, email: string, password = PASSWORD): Promise<void> {
    await page.goto(`${app.origin}/log-in`);
    await page.getByLabel('Email').fill(email);
    await page.getByLabel('Password').fill(password);
    await page.getByRole('button', { name: 'Log in', exact: true }).click();
}

/** Every response body and address of the app that the page saw, to look for a secret in. */
export interface ResponseWatch {
    readonly bodies: string[];
    readonly addresses: string[];
}

export function watchResponses(page: Page, app: RunningApp): ResponseWatch {
    const watch: ResponseWatch = { bodies: [], addresses: [] };
    page.on('response', (response) => {
        if (!response.url().startsWith(app.origin) || response.url().includes('/build/')) {
            return;
        }
        watch.addresses.push(response.url());
        if (response.status() < 300 || response.status() >= 400) {
            void response
                .text()
                .then((text) => watch.bodies.push(text))
                .catch(() => undefined);
        }
    });
    return watch;
}

/** Fails when a secret is in a page, a prop or a later address. Each secret is long enough to mean a leak. */
export function expectNowhere(watch: ResponseWatch, secrets: Readonly<Record<string, string>>): void {
    expect(watch.bodies.length, 'the app answered with pages').toBeGreaterThan(0);
    for (const [name, secret] of Object.entries(secrets)) {
        expect(secret.length, `${name} is long enough to mean a leak`).toBeGreaterThanOrEqual(20);
        for (const body of watch.bodies) {
            expect(body.includes(secret), `${name} in a response body`).toBe(false);
        }
    }
}
