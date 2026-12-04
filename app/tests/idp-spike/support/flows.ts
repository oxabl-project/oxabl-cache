import { createHash, randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { expect, type Browser, type Page } from '@playwright/test';
import { CLIENT_ID, ISSUER, ORIGIN, REALM, postForm, USER } from './keycloak';

const AUTHORIZE = `${ORIGIN}/realms/${REALM}/protocol/openid-connect/auth`;

/** The claims of a JWT, without checking anything: the harness reads what Keycloak sent. */
export function claimsOf(jwt: string): Record<string, unknown> {
    const payload = jwt.split('.')[1];
    if (payload === undefined) {
        throw new Error('not a JWT');
    }
    return JSON.parse(Buffer.from(payload, 'base64url').toString('utf8')) as Record<string, unknown>;
}

/** Fills Keycloak's login form as the realm's one user. */
export async function keycloakLogin(page: Page): Promise<void> {
    await page.locator('input[name="username"]').fill(USER.username);
    await page.locator('input[name="password"]').fill(USER.password);
    await page.locator('#kc-login').click();
}

/**
 * Keycloak's form when `prompt=login` meets a single sign-on session: it names the known user and
 * asks only for the password again.
 */
export async function keycloakReauthenticate(page: Page): Promise<void> {
    await expect(page.getByText('Please re-authenticate to continue'), 'prompt=login asks again').toBeVisible();
    await page.locator('input[name="password"]').fill(USER.password);
    await page.locator('#kc-login').click();
}

/**
 * The authorization code grant with PKCE and a loopback redirect, driven in `page`: what `join`
 * does, for a harness that needs an ID token of its own. The redirect port is a free one.
 */
export async function loopbackIdToken(
    ca: Buffer,
    browser: Browser,
    options: { nonce?: string; scope?: string; clientId?: string } = {},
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
        client_id: options.clientId ?? CLIENT_ID,
        redirect_uri: redirectUri,
        scope: options.scope ?? 'openid profile email',
        state,
        code_challenge: createHash('sha256').update(verifier).digest('base64url'),
        code_challenge_method: 'S256',
        ...(options.nonce === undefined ? {} : { nonce: options.nonce }),
    }).toString();
    // A context of its own, so no single sign-on session of an earlier login skips the form.
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    try {
        const page = await context.newPage();
        await page.goto(url.toString());
        await keycloakLogin(page);
        const back = await received;
        expect(back.searchParams.get('state')).toBe(state);
        const code = back.searchParams.get('code');
        expect(code, `the redirect carries a code: ${back.toString()}`).not.toBeNull();
        const redeemed = await postForm(ca, 'token', {
            grant_type: 'authorization_code',
            code: code ?? '',
            redirect_uri: redirectUri,
            client_id: options.clientId ?? CLIENT_ID,
            code_verifier: verifier,
        });
        expect(redeemed.status, JSON.stringify(redeemed.json)).toBe(200);
        return { idToken: String(redeemed.json['id_token']), redirectUri };
    } finally {
        await context.close();
    }
}

/** Completes a device grant's verification page, with the user code in its address, as the realm's user. */
export async function approveDevice(page: Page, verificationUriComplete: string): Promise<void> {
    await page.goto(verificationUriComplete);
    await keycloakLogin(page);
    // The device grant always shows a consent page.
    await page.getByRole('button', { name: 'Yes' }).click();
    await expect(page.getByText(/device login successful|login successful/i)).toBeVisible();
}

/**
 * A device grant driven by hand, with or without the PKCE challenge, as a client that sent one
 * would: returns the device authorization's status and, when it went through and the user approved,
 * the token endpoint's answer.
 */
export async function deviceGrant(
    ca: Buffer,
    browser: Browser,
    pkce: boolean,
): Promise<{ authorizationStatus: number; authorization: Record<string, unknown>; token?: Record<string, unknown> }> {
    const verifier = randomBytes(32).toString('base64url');
    const authorized = await postForm(ca, 'device', {
        client_id: CLIENT_ID,
        scope: 'openid',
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
    const redeemed = await postForm(ca, 'token', {
        grant_type: 'urn:ietf:params:oauth:grant-type:device_code',
        device_code: String(authorized.json['device_code']),
        client_id: CLIENT_ID,
        ...(pkce ? { code_verifier: verifier } : {}),
    });
    return { authorizationStatus: 200, authorization: authorized.json, token: redeemed.json };
}

export { ISSUER };
