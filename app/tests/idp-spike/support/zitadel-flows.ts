import { createHash, randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { expect, type Browser, type Locator, type Page } from '@playwright/test';
import { ORIGIN, postForm, USER } from './zitadel';

const AUTHORIZE = `${ORIGIN}/oauth/v2/authorize`;

/**
 * Fills one field of the login and presses its button. The pages are server-rendered and then
 * hydrated, and hydration can clear a value typed before it ends: the button stays disabled until
 * the value stays, so the fill is repeated until it does.
 */
async function submitField(page: Page, field: Locator, value: string): Promise<void> {
    const button = page.getByRole('button', { name: 'Continue' });
    await expect(async () => {
        await field.fill(value);
        await expect(button).toBeEnabled({ timeout: 1000 });
    }).toPass();
    await button.click();
}

/**
 * Fills the sign-in pages of Zitadel's login (the one the authorization endpoint uses): the login
 * name, then the password. With a session at Zitadel and `prompt=login`, the same two pages ask again.
 */
export async function zitadelLogin(page: Page): Promise<void> {
    await submitField(page, page.locator('input[name="loginName"]'), USER.username);
    await submitField(page, page.locator('input[type="password"]'), USER.password);
}

/**
 * Completes the device grant's verification page, with the user code in its address. The device
 * page is served by Zitadel's older login, which differs from the one above: "Next" buttons, a
 * two-factor set-up offer ("Skip") on a first sign-in, and a consent page ("Allow").
 */
export async function approveDevice(page: Page, verificationUriComplete: string): Promise<void> {
    await page.goto(verificationUriComplete);
    await page.locator('input[name="loginName"]').fill(USER.username);
    await page.getByRole('button', { name: 'Next' }).click();
    await page.locator('input[type="password"]').fill(USER.password);
    await page.getByRole('button', { name: 'Next' }).click();
    const skip = page.getByRole('button', { name: 'Skip' });
    const allow = page.getByRole('button', { name: 'Allow' });
    await skip.or(allow).first().waitFor();
    if (await skip.isVisible()) {
        await skip.click();
    }
    await allow.click();
    await expect(page.getByText('Device authorization approved')).toBeVisible();
}

/**
 * The authorization code grant with PKCE and a loopback redirect, driven in a browser context of
 * its own: what `join` does, for a harness that needs an ID token of its own. The redirect port is
 * a free one.
 */
export async function loopbackIdToken(
    ca: Buffer,
    browser: Browser,
    clientId: string,
    options: { nonce?: string; scope?: string } = {},
): Promise<{ idToken: string; redirectUri: string }> {
    const redirect = Promise.withResolvers<string>();
    const received = new Promise<URL>((resolve) => {
        const listener = createServer((incoming, outgoing) => {
            outgoing.writeHead(200, { 'content-type': 'text/plain' }).end('signed in');
            resolve(new URL(incoming.url ?? '/', 'http://127.0.0.1'));
            listener.close();
        });
        listener.listen(0, '127.0.0.1', () => {
            redirect.resolve(`http://127.0.0.1:${String((listener.address() as AddressInfo).port)}/callback`);
        });
    });
    const redirectUri = await redirect.promise;
    const verifier = randomBytes(32).toString('base64url');
    const state = randomBytes(8).toString('hex');
    const url = new URL(AUTHORIZE);
    url.search = new URLSearchParams({
        response_type: 'code',
        client_id: clientId,
        redirect_uri: redirectUri,
        scope: options.scope ?? 'openid profile email',
        state,
        code_challenge: createHash('sha256').update(verifier).digest('base64url'),
        code_challenge_method: 'S256',
        ...(options.nonce === undefined ? {} : { nonce: options.nonce }),
    }).toString();
    // A context of its own, so no session at Zitadel from an earlier sign-in skips the form.
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    try {
        const page = await context.newPage();
        await page.goto(url.toString());
        await zitadelLogin(page);
        const back = await received;
        expect(back.searchParams.get('state')).toBe(state);
        const code = back.searchParams.get('code');
        expect(code, `the redirect carries a code: ${back.toString()}`).not.toBeNull();
        const redeemed = await postForm(ca, '/oauth/v2/token', {
            grant_type: 'authorization_code',
            code: code ?? '',
            redirect_uri: redirectUri,
            client_id: clientId,
            code_verifier: verifier,
        });
        expect(redeemed.status, JSON.stringify(redeemed.json)).toBe(200);
        return { idToken: String(redeemed.json['id_token']), redirectUri };
    } finally {
        await context.close();
    }
}

/**
 * A device grant driven by hand, with or without the PKCE challenge, as a client that sent one
 * would: returns the device authorization's status and, when it went through and the user approved,
 * the token endpoint's answer.
 */
export async function deviceGrant(
    ca: Buffer,
    browser: Browser,
    clientId: string,
    pkce: boolean,
): Promise<{ authorizationStatus: number; authorization: Record<string, unknown>; token?: Record<string, unknown> }> {
    const verifier = randomBytes(32).toString('base64url');
    const authorized = await postForm(ca, '/oauth/v2/device_authorization', {
        client_id: clientId,
        scope: 'openid profile email',
        ...(pkce
            ? {
                  code_challenge: createHash('sha256').update(verifier).digest('base64url'),
                  code_challenge_method: 'S256',
              }
            : {}),
    });
    if (authorized.status !== 200) {
        return { authorizationStatus: authorized.status, authorization: authorized.json };
    }
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    try {
        await approveDevice(await context.newPage(), String(authorized.json['verification_uri_complete']));
    } finally {
        await context.close();
    }
    const redeemed = await postForm(ca, '/oauth/v2/token', {
        grant_type: 'urn:ietf:params:oauth:grant-type:device_code',
        device_code: String(authorized.json['device_code']),
        client_id: clientId,
        ...(pkce ? { code_verifier: verifier } : {}),
    });
    return { authorizationStatus: 200, authorization: authorized.json, token: redeemed.json };
}
