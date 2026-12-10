import { expect, policyTest, STRIPE_SECRET_KEY, STRIPE_WEBHOOK_SECRET } from './support/fixtures';
import { logIn, newEmail, PASSWORD } from './support/accounts';
import { organizationWithTenant } from './support/wizard';

const TEAM_BYTES = 53687091200;

policyTest(
    'an owner picks a plan through Checkout, and Stripe’s event sets its limits on the tenant',
    async ({ page, hostedApp: app, world, stripe }) => {
        const email = newEmail();
        const id = await organizationWithTenant(page, app, world, email);
        // A new session has no recent confirmation.
        await page.context().clearCookies();
        await logIn(page, app, email);
        await expect(page).toHaveURL(`${app.origin}/account`);
        await page.goto(`${app.origin}/orgs/${id}`);
        await page.getByRole('navigation', { name: 'Organization' }).getByRole('link', { name: 'billing' }).click();
        await expect(page).toHaveURL(`${app.origin}/orgs/${id}/billing`);
        await expect(page.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible();
        const plan = page.getByRole('region', { name: 'Plan', exact: true });
        await expect(plan.getByText('Starter', { exact: true })).toBeVisible();

        // A write without a recent confirmation sends nothing to Stripe: the password, once, brings the owner back
        // and the plan chosen before it is sent then.
        const untouched = stripe.calls.length;
        await page.getByRole('button', { name: 'Choose Team' }).click();
        await expect(page).toHaveURL(`${app.origin}/confirm-password`);
        expect(stripe.calls.length).toBe(untouched);
        // Stripe refuses that one: the page says so, and the app logs it without the key.
        stripe.refuseNext();
        await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
        await page.getByRole('button', { name: 'Confirm' }).click();
        await expect(page).toHaveURL(`${app.origin}/orgs/${id}/billing`);
        await expect(page.getByRole('alert')).toHaveText(
            /^Stripe did not take the request \(Stripe answered 400 \(parameter_invalid\)\)/u,
        );

        const before = stripe.calls.length;
        await page.getByRole('button', { name: 'Choose Team' }).click();

        await expect(page).toHaveURL(new RegExp(`^${stripe.url}/checkout/cs_test_[0-9a-f]+$`, 'u'));
        await expect(page.getByRole('heading', { name: 'Fake Stripe' })).toBeVisible();
        const calls = stripe.calls.slice(before);
        expect(calls.map((call) => call.path)).toEqual(['/v1/customers', '/v1/checkout/sessions']);
        expect(calls[0]?.form.get('metadata[organization]')).toBe(id);
        const session = calls[1]?.form;
        expect(session?.get('line_items[0][price]')).toBe('price_browserTeam');
        expect(session?.get('success_url')).toBe(`${app.origin}/orgs/${id}/billing?checkout=done`);
        expect(session?.get('cancel_url')).toBe(`${app.origin}/orgs/${id}/billing?checkout=canceled`);
        expect(calls.every((call) => call.authorization === `Bearer ${STRIPE_SECRET_KEY}`)).toBe(true);
        expect(calls.every((call) => call.idempotencyKey !== '')).toBe(true);

        // Stripe tells the app that the Checkout session completed.
        const event = JSON.stringify({
            id: `evt_browser${String(Date.now())}`,
            object: 'event',
            type: 'checkout.session.completed',
            created: Math.floor(Date.now() / 1000),
            livemode: false,
            data: {
                object: {
                    id: 'cs_test_done',
                    object: 'checkout.session',
                    mode: 'subscription',
                    payment_status: 'paid',
                    customer: session?.get('customer'),
                    client_reference_id: id,
                    subscription: 'sub_browserTeam0001',
                    metadata: { organization: id, plan: 'team' },
                },
            },
        });
        const hook = await fetch(`${app.origin}/hooks/stripe`, {
            method: 'POST',
            headers: {
                'content-type': 'application/json',
                'stripe-signature': stripe.sign(STRIPE_WEBHOOK_SECRET, event),
            },
            body: event,
        });
        expect(hook.status).toBe(200);

        await page.goto(`${app.origin}/orgs/${id}/billing?checkout=done`);
        await expect(page.locator('[data-state=checkout-done]')).toBeVisible();
        await expect(
            page.getByRole('region', { name: 'Plan', exact: true }).getByText('Team', { exact: true }),
        ).toBeVisible();
        await expect(page.locator('[data-plan=team] [data-state=current]')).toBeVisible();
        const tenants = await world.tenants();
        expect(tenants.find((tenant) => tenant.name === id)?.hard_bytes).toBe(TEAM_BYTES);

        // The portal opens for the organization's customer.
        await page.getByRole('button', { name: 'Open the Stripe portal' }).click();
        await expect(page).toHaveURL(new RegExp(`^${stripe.url}/portal/bps_[0-9a-f]+$`, 'u'));

        const log = app.log();
        expect(log).toContain('a call to Stripe failed');
        expect(log.includes(STRIPE_SECRET_KEY), 'the Stripe key is in the app’s log').toBe(false);
        expect(log.includes(STRIPE_WEBHOOK_SECRET), 'the webhook secret is in the app’s log').toBe(false);
    },
);

policyTest(
    'Back from Stripe does not send the plan chosen before the confirmation again',
    async ({ page, hostedApp: app, world, stripe }) => {
        const email = newEmail();
        const id = await organizationWithTenant(page, app, world, email);
        await page.context().clearCookies();
        await logIn(page, app, email);
        await expect(page).toHaveURL(`${app.origin}/account`);
        await page.goto(`${app.origin}/orgs/${id}/billing`);

        await page.getByRole('button', { name: 'Choose Team' }).click();
        await expect(page).toHaveURL(`${app.origin}/confirm-password`);
        await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
        await page.getByRole('button', { name: 'Confirm' }).click();
        await expect(page).toHaveURL(new RegExp(`^${stripe.url}/checkout/cs_test_[0-9a-f]+$`, 'u'));
        const sent = stripe.calls.length;

        const plans: string[] = [];
        page.on('request', (request) => {
            if (request.method() === 'POST' && request.url().endsWith('/billing/plan')) {
                plans.push(request.url());
            }
        });
        await page.goBack();
        await expect(page).toHaveURL(`${app.origin}/orgs/${id}/billing`);
        await expect(page.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible();
        // The page sends a held write right after it renders; give it the time a wrong send needs.
        await page.waitForLoadState('networkidle');
        await page.waitForTimeout(500);
        expect(plans, 'the plan was sent again').toEqual([]);
        expect(stripe.calls.length).toBe(sent);
    },
);
