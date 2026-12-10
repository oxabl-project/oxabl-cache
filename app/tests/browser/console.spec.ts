import { randomBytes } from 'node:crypto';
import type { Page } from '@playwright/test';
import { expectNowhere, PASSWORD, verifiedAccount, watchResponses } from './support/accounts';
import { operatorAccount } from './support/console';
import { expect, policyTest, STRIPE_SECRET_KEY } from './support/fixtures';
import { signIn, signInAsAdmin, signInUrl } from './support/flows';
import { authenticatorOf, giveCode } from './support/two_factor';
import { confirmPassword } from './support/wizard';

function tenantName(): string {
    return `console-${randomBytes(4).toString('hex')}`;
}

function panelOf(page: Page, title: string) {
    return page.getByRole('region', { name: title, exact: true });
}

policyTest(
    'an operator suspends, resumes and limits a tenant, each with a reason, after a re-authentication',
    async ({ page, hostedApp, world }) => {
        const responses = watchResponses(page, hostedApp);
        const name = tenantName();
        const tenant = await world.newTenant(name);
        await operatorAccount(page, hostedApp);

        await page.goto(`${hostedApp.origin}/console`);
        await expect(page.getByRole('heading', { name: 'Tenants', level: 1 })).toBeVisible();
        await page.getByRole('link', { name: new RegExp(name, 'u') }).click();
        await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible();
        await expect(page).toHaveURL(`${hostedApp.origin}/console/tenants/${tenant}`);

        // A write without a recent confirmation goes through it first, comes back here and is sent then.
        await panelOf(page, 'Suspend').getByLabel('Reason').fill('abuse report');
        await panelOf(page, 'Suspend').getByRole('button', { name: 'Suspend the tenant' }).click();
        await expect(page).toHaveURL(`${hostedApp.origin}/confirm-password`);
        expect((await world.tenants()).find((each) => each.name === name)?.status).toBe('active');
        await confirmPassword(page, hostedApp);
        await expect(page).toHaveURL(`${hostedApp.origin}/console/tenants/${tenant}`);
        await expect(page.getByText('The tenant is suspended.', { exact: false })).toBeVisible();
        expect((await world.tenants()).find((each) => each.name === name)?.status).toBe('suspended');
        await expect(panelOf(page, 'Tenant').locator('[data-status=suspended]')).toBeVisible();
        await expect(panelOf(page, 'Console actions').getByRole('cell', { name: 'abuse report' })).toBeVisible();

        await panelOf(page, 'Resume').getByLabel('Reason').fill('resolved with the customer');
        await panelOf(page, 'Resume').getByRole('button', { name: 'Resume the tenant' }).click();
        await expect(page.getByText('The tenant is active again.')).toBeVisible();
        expect((await world.tenants()).find((each) => each.name === name)?.status).toBe('active');

        await panelOf(page, 'Limits').getByLabel('Stored bytes').fill('1073741824');
        await panelOf(page, 'Limits').getByLabel('Reason').fill('a smaller trial');
        await panelOf(page, 'Limits').getByRole('button', { name: 'Set the limits' }).click();
        await expect(page.getByText("The tenant's limits are set.")).toBeVisible();
        expect((await world.tenants()).find((each) => each.name === name)?.hard_bytes).toBe(1073741824);
        await expect(panelOf(page, 'Console actions').getByRole('cell', { name: 'a smaller trial' })).toBeVisible();

        const secret = /^oxo_[^_]+_(.+)$/u.exec(world.appOperatorToken)?.[1] ?? '';
        expectNowhere(responses, { 'the operator token': world.appOperatorToken, 'its secret': secret });
        expect(hostedApp.log()).not.toContain(world.appOperatorToken);
    },
);

policyTest(
    'limits sent without a recent confirmation are set after the password and the code, without typing them again',
    async ({ page, hostedApp, world }) => {
        const name = tenantName();
        const tenant = await world.newTenant(name);
        await operatorAccount(page, hostedApp);
        const tenantPage = `${hostedApp.origin}/console/tenants/${tenant}`;
        await page.goto(tenantPage);

        await panelOf(page, 'Limits').getByLabel('Stored bytes').fill('21474836480');
        await panelOf(page, 'Limits').getByLabel('Reason').fill('a larger customer');
        await panelOf(page, 'Limits').getByRole('button', { name: 'Set the limits' }).click();
        await expect(page).toHaveURL(`${hostedApp.origin}/confirm-password`);
        expect((await world.tenants()).find((each) => each.name === name)?.hard_bytes).not.toBe(21474836480);

        // The password, then the code: nothing typed on the tenant's page again.
        await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
        await page.getByRole('button', { name: 'Confirm' }).click();
        await expect(page).toHaveURL(`${hostedApp.origin}/confirm-password/two-factor`);
        const authenticator = authenticatorOf(page);
        if (authenticator === undefined) {
            throw new Error('the operator has an authenticator');
        }
        await giveCode(page, authenticator);

        await expect(page).toHaveURL(tenantPage);
        await expect(page.getByText("The tenant's limits are set.")).toBeVisible();
        expect((await world.tenants()).find((each) => each.name === name)?.hard_bytes).toBe(21474836480);
        const audit = panelOf(page, 'Console actions').getByRole('cell', { name: 'a larger customer' });
        await expect(audit).toHaveCount(1);

        // A new view of the page does not send it again.
        await page.reload();
        await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible();
        await expect(audit).toHaveCount(1);
    },
);

policyTest(
    'a page opened in a second tab while the operator confirms drops the held limits',
    async ({ page, hostedApp, world }) => {
        const name = tenantName();
        const tenant = await world.newTenant(name);
        await operatorAccount(page, hostedApp);
        const tenantPage = `${hostedApp.origin}/console/tenants/${tenant}`;
        await page.goto(tenantPage);
        await panelOf(page, 'Limits').getByLabel('Stored bytes').fill('21474836480');
        await panelOf(page, 'Limits').getByLabel('Reason').fill('a second tab');
        await panelOf(page, 'Limits').getByRole('button', { name: 'Set the limits' }).click();
        await expect(page).toHaveURL(`${hostedApp.origin}/confirm-password`);

        // The same session in another tab: the operator looks at the tenant instead of confirming.
        const other = await page.context().newPage();
        await other.goto(tenantPage);
        await expect(other.getByRole('heading', { name, level: 1 })).toBeVisible();
        await other.close();

        await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
        await page.getByRole('button', { name: 'Confirm' }).click();
        await expect(page).toHaveURL(`${hostedApp.origin}/confirm-password/two-factor`);
        const authenticator = authenticatorOf(page);
        if (authenticator === undefined) {
            throw new Error('the operator has an authenticator');
        }
        await giveCode(page, authenticator);
        await expect(page).toHaveURL(tenantPage);
        await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible();

        // Nothing is sent: the limits the operator walked away from stay unset.
        await page.waitForLoadState('networkidle');
        await page.waitForTimeout(500);
        await expect(page.getByText("The tenant's limits are set.")).toHaveCount(0);
        expect((await world.tenants()).find((each) => each.name === name)?.hard_bytes).not.toBe(21474836480);
    },
);

policyTest('an account without the operator role gets 403 in the console', async ({ page, hostedApp }) => {
    await verifiedAccount(page, hostedApp);

    const response = await page.goto(`${hostedApp.origin}/console`);

    expect(response?.status()).toBe(403);
});

policyTest(
    'the health page reads the server and Stripe, and changes nothing at Stripe',
    async ({ page, hostedApp, stripe }) => {
        stripe.setEndpoints([
            {
                id: 'we_browserEndpoint',
                object: 'webhook_endpoint',
                url: `${hostedApp.origin}/hooks/stripe`,
                api_version: '2026-06-24.dahlia',
                enabled_events: [
                    'checkout.session.completed',
                    'customer.subscription.created',
                    'customer.subscription.updated',
                    'customer.subscription.deleted',
                    'invoice.paid',
                ],
                status: 'enabled',
            },
        ]);
        const before = stripe.calls.length;
        const responses = watchResponses(page, hostedApp);
        await operatorAccount(page, hostedApp);

        await page.goto(`${hostedApp.origin}/console/health`);

        await expect(page.getByRole('heading', { name: 'Health', level: 1 })).toBeVisible();
        await expect(panelOf(page, 'Cache server').getByText('ok').first()).toBeVisible();
        const checks = panelOf(page, 'Stripe');
        await expect(checks.locator('[data-check=endpoint][data-state=ok]')).toBeVisible();
        await expect(checks.locator('[data-check=api_version][data-state=ok]')).toBeVisible();
        await expect(checks.locator('[data-check=events][data-state=problem]')).toHaveText(
            'Problem: The endpoint does not enable invoice.payment_failed.',
        );
        await expect(checks.locator('[data-check=portal][data-state=ok]')).toBeVisible();
        await expect(checks.locator('[data-check=portal_prices]')).toHaveText(
            "OK: The portal offers every paid plan's price.",
        );
        await expect(checks.getByRole('cell', { name: 'we_browserEndpoint' })).toBeVisible();
        const calls = stripe.calls.slice(before);
        expect(calls.length).toBeGreaterThan(0);
        expect(calls.every((call) => call.method === 'GET')).toBe(true);
        expectNowhere(responses, { 'the Stripe key': STRIPE_SECRET_KEY });
    },
);

policyTest(
    'self-hosted, the operator tenant’s admin uses the console after the member sign-in',
    async ({ page, consoleApp, world }) => {
        await page.goto(`${consoleApp.origin}/console`);
        await expect(page).toHaveURL(signInUrl(consoleApp, world));

        await signInAsAdmin(page, consoleApp, world);
        await page.goto(`${consoleApp.origin}/console`);

        await expect(page.getByRole('heading', { name: 'Tenants', level: 1 })).toBeVisible();
        await expect(page.getByRole('link', { name: new RegExp(world.tenant, 'u') })).toBeVisible();
        await page.goto(`${consoleApp.origin}/console/health`);
        await expect(panelOf(page, 'Cache server').getByText('ok').first()).toBeVisible();
        await expect(panelOf(page, 'Stripe')).toHaveCount(0);
    },
);

policyTest('self-hosted, a member who is not a tenant admin gets 403', async ({ page, consoleApp, world }) => {
    await signIn(page, consoleApp, world);

    const response = await page.goto(`${consoleApp.origin}/console`);

    expect(response?.status()).toBe(403);
});
