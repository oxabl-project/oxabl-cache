import { appendFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { expectNowhere, watchResponses } from '../browser/support/accounts';
import { startApp, type RunningApp } from '../browser/support/app';
import { operatorAccount } from '../browser/support/console';
import { call, exited, startServer } from './support/stack';
import { billingPlans, ensurePrices, note, redact, sandboxKey, setLedger } from './support/stripe';

/**
 * What the operator console's Stripe panel finds against the real sandbox, one line each. The
 * panel's findings depend on how the sandbox is set up, so the spec records them and asserts only
 * what holds whatever the sandbox's endpoints and portal are.
 */
const RESULTS =
    process.env['STRIPE_LIVE_CONSOLE_RESULTS'] ??
    path.join(import.meta.dirname, '../../test-results/stripe-live-console.log');

/** Not a real secret: the panel never uses it, and a leak check needs a value of its own to look for. */
const WEBHOOK_SECRET = 'whsec_fake-console-live-check-secret';

const STATES = ['ok', 'problem', 'unknown'];

function record(step: string, outcome: string): void {
    appendFileSync(RESULTS, `${step}: ${outcome}\n`);
}

test.skip(sandboxKey() === undefined, 'STRIPE_TEST_KEY is not set');

interface Finding {
    readonly name: string;
    readonly state: string;
    readonly text: string;
}

async function findings(page: Page): Promise<Finding[]> {
    const items = page.locator('[aria-label="Stripe checks"] [data-check]');
    return Promise.all(
        (await items.all()).map(async (item) => ({
            name: (await item.getAttribute('data-check')) ?? '',
            state: (await item.getAttribute('data-state')) ?? '',
            text: (await item.innerText()).replace(/\s+/gu, ' ').trim(),
        })),
    );
}

test('the console’s Stripe panel renders, states every finding, names the permission a 403 lacks, and leaks no secret', async ({
    page,
}) => {
    mkdirSync(path.dirname(RESULTS), { recursive: true });
    writeFileSync(RESULTS, '');
    setLedger(RESULTS);
    const key = sandboxKey() ?? '';
    const dir = mkdtempSync(path.join(process.env['STRIPE_LIVE_DIR'] ?? tmpdir(), 'oxabl-stripe-live-console-'));
    let server: Awaited<ReturnType<typeof startServer>> | undefined;
    let app: RunningApp | undefined;
    try {
        const prices = await ensurePrices();
        server = await startServer(dir);
        const token = (
            (await call(server.adminUrl, server.operator, 'POST', '/admin/v1/operator-tokens', {
                name: 'app',
                scopes: ['tenants:read', 'tenants:write', 'tenants:delete', 'usage', 'health'],
            })) as { token: string }
        ).token;
        app = await startApp(server.publicUrl, {
            hosted: true,
            env: {
                OPERATOR_CONSOLE: 'true',
                OXABL_OPERATOR_TOKEN: token,
                STRIPE_SECRET_KEY: key,
                STRIPE_WEBHOOK_SECRET: WEBHOOK_SECRET,
                BILLING_PLANS: billingPlans(prices),
            },
        });
        const responses = watchResponses(page, app);
        await operatorAccount(page, app);

        const answer = await page.goto(`${app.origin}/console/health`);
        expect(answer?.status(), 'the health page answers').toBe(200);
        await expect(page.getByRole('heading', { name: 'Health', level: 1 })).toBeVisible();
        const stripe = page.getByRole('region', { name: 'Stripe', exact: true });
        await expect(stripe).toBeVisible();
        await expect(stripe.locator('[aria-label="Stripe checks"] [data-check]').first()).toBeVisible();

        const found = await findings(page);
        expect(found.length, 'the panel shows findings').toBeGreaterThan(0);
        for (const finding of found) {
            expect(finding.name, 'a finding has a name').not.toBe('');
            expect(STATES, `${finding.name} has a state`).toContain(finding.state);
            record('finding', `${finding.name} ${finding.state}: ${redact(finding.text)}`);
            // A 403 from Stripe says which permission the restricted key lacks.
            if (/\b403\b/u.test(finding.text) || finding.text.includes('may not read')) {
                expect(finding.text, `${finding.name}: a 403 names a permission`).toMatch(/the permission ".+: .+"/u);
            }
        }
        const facts = (
            await stripe
                .locator('dl')
                .first()
                .innerText()
                .catch(() => '')
        )
            .replace(/\s+/gu, ' ')
            .trim();
        record('facts', redact(facts));
        const endpoints = await stripe
            .getByRole('table', { name: 'Webhook endpoints' })
            .innerText()
            .catch(() => 'no endpoint table: the key may not read endpoints');
        record('endpoints', redact(endpoints.replace(/\s+/gu, ' ').trim()));

        expect(key.length).toBeGreaterThanOrEqual(20);
        expect(WEBHOOK_SECRET.length).toBeGreaterThanOrEqual(20);
        expectNowhere(responses, { 'the Stripe key': key, 'the webhook secret': WEBHOOK_SECRET });
        const log = app.log();
        expect(log.includes(key), 'the Stripe key is in the app’s log').toBe(false);
        expect(log.includes(WEBHOOK_SECRET), 'the webhook secret is in the app’s log').toBe(false);
        note('stopped the app and the cache server');
    } finally {
        await app?.stop();
        if (server !== undefined) {
            server.server.kill('SIGTERM');
            await exited(server.server);
        }
        rmSync(dir, { recursive: true, force: true });
    }
});
