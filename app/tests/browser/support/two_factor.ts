import { createHmac } from 'node:crypto';
import { expect, test, type Page } from '@playwright/test';
import { PASSWORD, logIn } from './accounts';
import type { RunningApp } from './app';

const STEP_MS = 30_000;
const BASE32 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';

function decode(secret: string): Buffer {
    let bits = 0;
    let count = 0;
    const bytes: number[] = [];
    for (const char of secret.replaceAll(/\s/gu, '').toUpperCase()) {
        const value = BASE32.indexOf(char);
        if (value < 0) {
            throw new Error(`not base32: ${char}`);
        }
        bits = ((bits << 5) | value) & 0xffff;
        count += 5;
        if (count >= 8) {
            count -= 8;
            bytes.push((bits >> count) & 0xff);
        }
    }
    return Buffer.from(bytes);
}

/** The six-digit code of `step` (RFC 6238 with SHA-1), as an authenticator app shows it. */
export function codeAt(secret: string, step: number): string {
    const counter = Buffer.alloc(8);
    counter.writeBigUInt64BE(BigInt(step));
    const digest = createHmac('sha1', decode(secret)).update(counter).digest();
    const offset = (digest.at(-1) ?? 0) & 0x0f;
    const value = digest.readUInt32BE(offset) & 0x7fffffff;
    return String(value % 1_000_000).padStart(6, '0');
}

/**
 * An authenticator app on the test's phone. The app accepts the step before and after the current one,
 * and each step once, so a code is the current step, or the next one when the current one is used; past
 * that, it waits for the clock. It never offers the step before: the app's clock may pass into the next
 * step before the code arrives.
 */
export class Authenticator {
    #lastStep = Number.NEGATIVE_INFINITY;

    constructor(readonly secret: string) {}

    async code(): Promise<string> {
        for (;;) {
            const now = Math.floor(Date.now() / STEP_MS);
            const step = Math.max(now, this.#lastStep + 1);
            if (step <= now + 1) {
                this.#lastStep = step;
                return codeAt(this.secret, step);
            }
            // Waiting for the clock is not the test's work: give the test that time on top of its timeout.
            const waitMs = (now + 1) * STEP_MS - Date.now() + 50;
            const info = test.info();
            info.setTimeout(info.timeout + waitMs);
            await new Promise((resolve) => setTimeout(resolve, waitMs));
        }
    }
}

const phones = new WeakMap<Page, Authenticator>();

/** The authenticator app of the account that turned two-factor sign-in on in this page. */
export function authenticatorOf(page: Page): Authenticator | undefined {
    return phones.get(page);
}

/** Types the next code on the second-factor page and goes on. */
export async function giveCode(page: Page, authenticator: Authenticator): Promise<void> {
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(/Two-factor sign-in|Confirm it is you/u);
    await page.getByLabel('Code', { exact: true }).fill(await authenticator.code());
    await page.getByRole('button', { name: 'Continue' }).click();
}

/**
 * Turns two-factor sign-in on for the logged-in account through its pages: it confirms the password,
 * reads the key, checks that the QR code loaded, and types the app's code. Returns the authenticator and the
 * recovery codes the page showed once.
 */
export async function turnOnTwoFactor(
    page: Page,
    app: RunningApp,
): Promise<{ authenticator: Authenticator; codes: string[] }> {
    await page.goto(`${app.origin}/account/two-factor`);
    await expect(page).toHaveURL(`${app.origin}/confirm-password`);
    await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
    await page.getByRole('button', { name: 'Confirm' }).click();
    await expect(page).toHaveURL(`${app.origin}/account/two-factor`);
    await page.getByRole('button', { name: 'Set up two-factor sign-in' }).click();

    const qr = page.getByRole('img', { name: 'QR code of the key' });
    await expect(qr).toBeVisible();
    await expect.poll(() => qr.evaluate((image: HTMLImageElement) => image.naturalWidth)).toBeGreaterThan(0);
    const secret = ((await page.locator('[data-state=secret]').textContent()) ?? '').replaceAll(/\s/gu, '');
    expect(secret).toMatch(/^[A-Z2-7]{32}$/u);
    const authenticator = new Authenticator(secret);
    await page.getByLabel('Code from the app').fill(await authenticator.code());
    await page.getByRole('button', { name: 'Turn on' }).click();

    await expect(page.getByRole('heading', { name: 'Recovery codes', level: 1 })).toBeVisible();
    const codes = await page.locator('[data-state=recovery-codes] code').allTextContents();
    expect(codes).toHaveLength(10);
    await page.getByRole('link', { name: 'I have kept them' }).click();
    await expect(page.locator('[data-state=on]')).toBeVisible();
    phones.set(page, authenticator);
    return { authenticator, codes };
}

/** Logs in with the password and the authenticator's code. */
export async function logInWithCode(
    page: Page,
    app: RunningApp,
    email: string,
    authenticator: Authenticator,
): Promise<void> {
    await logIn(page, app, email);
    await expect(page).toHaveURL(`${app.origin}/two-factor-challenge`);
    await giveCode(page, authenticator);
    await expect(page).toHaveURL(`${app.origin}/account`);
}

/** Logs the account out from its account page. */
export async function logOut(page: Page, app: RunningApp): Promise<void> {
    await page.goto(`${app.origin}/account`);
    await page.getByRole('button', { name: 'Log out' }).click();
    await expect(page).toHaveURL(`${app.origin}/log-in`);
}
