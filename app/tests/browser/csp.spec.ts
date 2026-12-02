import { expect, policyTest, test } from './support/fixtures';

const HEADERS = {
    'cross-origin-opener-policy': 'same-origin',
    'referrer-policy': 'no-referrer',
};

const DIRECTIVES = [
    "default-src 'none'",
    /^script-src 'nonce-[\w-]+' 'strict-dynamic' 'wasm-unsafe-eval'$/,
    /^style-src 'self' 'nonce-[\w-]+'$/,
    "img-src 'self' data:",
    "font-src 'self'",
    "connect-src 'self'",
    "worker-src 'self'",
    "frame-ancestors 'none'",
    "base-uri 'none'",
    "form-action 'self'",
    "require-trusted-types-for 'script'",
    'trusted-types oxabl-worker',
];

function nonceOf(policy: string): string {
    const nonce = /script-src 'nonce-([\w-]+)'/.exec(policy)?.[1];
    expect(nonce).toBeDefined();
    return nonce ?? '';
}

policyTest('every page carries the headers and the one nonce of its request', async ({ page, app }) => {
    const nonces = new Set<string>();
    for (const path of ['/', '/caches', '/nothing-here']) {
        const response = await page.goto(`${app.origin}${path}`);
        expect(response).not.toBeNull();
        const headers = response?.headers() ?? {};
        for (const [name, value] of Object.entries(HEADERS)) {
            expect(headers[name], `${path} ${name}`).toBe(value);
        }
        const policy = headers['content-security-policy'] ?? '';
        const directives = policy.split('; ');
        expect(directives, `${path} directives`).toHaveLength(DIRECTIVES.length);
        DIRECTIVES.forEach((expected, index) => {
            const actual = directives[index] ?? '';
            if (typeof expected === 'string') {
                expect(actual).toBe(expected);
            } else {
                expect(actual).toMatch(expected);
            }
        });

        const nonce = nonceOf(policy);
        nonces.add(nonce);
        const body = (await response?.text()) ?? '';
        expect(body).toContain(`<script type="module" src="/build/assets/app-`);
        expect(body).not.toMatch(new RegExp(`<script(?![^>]*nonce="${nonce}")[^>]*src=`));
        // Inertia's page data is an `application/json` data block, which the browser never runs.
        const inlineScripts = (body.match(/<script\b[^>]*>/g) ?? []).filter(
            (script) => !/\bsrc\s*=/.test(script) && !/\btype\s*=\s*["']?application\/json\b/i.test(script),
        );
        for (const script of inlineScripts) {
            expect(script, 'an inline script carries the nonce of its request').toContain(`nonce="${nonce}"`);
        }
    }
    expect(nonces.size, 'a new nonce for every request').toBe(3);
});

policyTest('a guest sees the sign-in form without the owner module', async ({ page, app }) => {
    await page.goto(`${app.origin}/caches`);

    await expect(page.getByRole('textbox', { name: 'Token' })).toBeVisible();
    await expect(page.getByRole('status')).toHaveCount(0);
});

policyTest('the owner worker and its WebAssembly use the fixed static policy', async ({ page, app }) => {
    await page.goto(`${app.origin}/caches`);
    await page.getByRole('textbox', { name: 'Token' }).fill(app.seeded.reader);
    await page.getByRole('button', { name: 'Sign in' }).click();

    // The fixture checks the worker response and every .wasm response it made.
    await expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible();
});

policyTest('a member signs in, sees the quota meter and signs out', async ({ page, app }) => {
    await page.goto(`${app.origin}/caches`);
    await page.getByRole('textbox', { name: 'Token' }).fill(app.seeded.reader);
    await page.getByRole('button', { name: 'Sign in' }).click();

    await expect(page.getByRole('heading', { name: 'erp' })).toBeVisible();
    await expect(page.getByText(app.seeded.cache)).toBeVisible();
    await expect(page.getByRole('meter')).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible();

    await page.reload();
    await expect(page.getByRole('heading', { name: 'erp' })).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible();

    await page.getByRole('button', { name: 'Sign out' }).click();
    await expect(page.getByRole('textbox', { name: 'Token' })).toBeVisible();
});

test('the policy is enforced: a string script address and an unsafe write are refused', async ({ page, app }) => {
    await page.goto(`${app.origin}/caches`);

    const refused = await page.evaluate(() => {
        const attempts: Record<string, string> = {};
        try {
            new Worker('/build/assets/anything.js');
            attempts['worker'] = 'allowed';
        } catch (error) {
            attempts['worker'] = String(error);
        }
        try {
            document.body.innerHTML = '<b>x</b>';
            attempts['innerHTML'] = 'allowed';
        } catch (error) {
            attempts['innerHTML'] = String(error);
        }
        return attempts;
    });

    expect(refused['worker']).toContain('TrustedScriptURL');
    expect(refused['innerHTML']).toContain('TrustedHTML');
});
