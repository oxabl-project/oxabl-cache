import { appendFileSync, mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test as base, type Frame, type Page } from '@playwright/test';
import { logIn, PASSWORD } from '../browser/support/accounts';
import { HANDLED, startStack, type Stack } from './support/stack';
import {
    advanceClock,
    API_VERSION,
    create,
    DEFAULT_PLAN,
    eventsSince,
    MARK,
    newClock,
    note,
    PREFIX,
    SANDBOX_PLANS,
    sandboxKey,
    setLedger,
    stripe,
    type StripeObject,
} from './support/stripe';

/** What each scenario found, and every Stripe object created and deleted, one line each. */
const RESULTS =
    process.env['STRIPE_LIVE_RESULTS'] ?? path.join(import.meta.dirname, '../../test-results/stripe-live.log');

const DAY = 24 * 60 * 60;
const SMALL = SANDBOX_PLANS[0];
const LARGE = SANDBOX_PLANS[1];

function record(step: string, outcome: string): void {
    appendFileSync(RESULTS, `${step}: ${outcome}\n`);
}

/** Objects to clean up after the run, whatever passed. */
const made = { subscriptions: new Set<string>(), customers: new Set<string>(), clocks: new Set<string>() };
/** The customers on a test clock: they go with their clock. */
const clocked = new Set<string>();
const startedAt = Math.floor(Date.now() / 1000) - 60;

interface OrganizationRow {
    plan: string | null;
    stripe_customer_id: string | null;
    stripe_subscription_id: string | null;
    stripe_subscription_item_id: string | null;
    subscription_status: string | null;
    paid_until: string | null;
    paid_at: string | null;
    payment_failed_at: string | null;
    grace_ends_at: string | null;
    billing_suspended_at: string | null;
    status: string;
    delete_after: string | null;
}

function row(stack: Stack, id: string): OrganizationRow {
    const found = stack.db
        .prepare(
            `SELECT plan, stripe_customer_id, stripe_subscription_id, stripe_subscription_item_id,
                    subscription_status, paid_until, paid_at, payment_failed_at, grace_ends_at,
                    billing_suspended_at, status, delete_after
             FROM organizations WHERE public_id = ?`,
        )
        .get(id) as OrganizationRow | undefined;
    if (found === undefined) {
        throw new Error(`no organization ${id}`);
    }
    return found;
}

/** A time the app stored, in Unix seconds. */
function seconds(stored: string | null): number {
    expect(stored, 'a stored time').not.toBeNull();
    const text = stored ?? '';
    const parsed = Date.parse(/[zZ]|[+-]\d\d:?\d\d$/u.test(text) ? text : `${text.replace(' ', 'T')}Z`);
    expect(Number.isNaN(parsed), `a time: ${text}`).toBe(false);
    return Math.floor(parsed / 1000);
}

async function tenant(stack: Stack, id: string): Promise<{ status: string; hard_bytes: number | null }> {
    return (await stack.operator('GET', `/admin/v1/tenants/${id}`)) as { status: string; hard_bytes: number | null };
}

/** Waits for Stripe's events to reach the app and change the organization. */
async function until(what: string, check: () => void | Promise<void>, timeout = 90_000): Promise<void> {
    await expect(async () => check(), what).toPass({ timeout, intervals: [1_000, 2_000, 3_000] });
}

const test = base.extend<object, { stack: Stack }>({
    stack: [
        async ({ browserName: _browser }, use) => {
            mkdirSync(path.dirname(RESULTS), { recursive: true });
            writeFileSync(RESULTS, '');
            setLedger(RESULTS);
            const stack = await startStack();
            record('setup', `stripe listen names API version ${stack.listenVersion}; the app pins ${API_VERSION}`);
            try {
                await use(stack);
            } finally {
                // Every customer the app made, also when a test stopped before it noted one.
                const rows = stack.db
                    .prepare(
                        'SELECT stripe_customer_id AS customer FROM organizations WHERE stripe_customer_id IS NOT NULL',
                    )
                    .all() as { customer: string }[];
                for (const { customer } of rows) {
                    if (!clocked.has(customer)) {
                        made.customers.add(customer);
                    }
                }
                await cleanUp();
                await stack.stop();
                note('stopped stripe listen, the app and the cache server');
            }
        },
        { scope: 'worker', timeout: 240_000 },
    ],
});

async function cleanUp(): Promise<void> {
    for (const subscription of made.subscriptions) {
        try {
            const canceled = await stripe('DELETE', `/v1/subscriptions/${subscription}`);
            note(`canceled subscription ${subscription} (${String(canceled['status'])})`);
        } catch (error) {
            note(`subscription ${subscription} not canceled: ${String(error)}`);
        }
    }
    for (const customer of made.customers) {
        try {
            const open = (await stripe('GET', '/v1/checkout/sessions', { customer, status: 'open' })) as {
                data: StripeObject[];
            };
            for (const session of open.data) {
                await stripe('POST', `/v1/checkout/sessions/${session.id}/expire`);
                note(`expired checkout.session ${session.id}`);
            }
            await stripe('DELETE', `/v1/customers/${customer}`);
            note(`deleted customer ${customer}`);
        } catch (error) {
            note(`customer ${customer} not deleted: ${String(error)}`);
        }
    }
    for (const clock of made.clocks) {
        try {
            await stripe('DELETE', `/v1/test_helpers/test_clocks/${clock}`);
            note(`deleted test_helpers.test_clock ${clock} (its customers and subscriptions with it)`);
        } catch (error) {
            note(`test clock ${clock} not deleted: ${String(error)}`);
        }
    }
}

test.describe.configure({ mode: 'serial' });
test.skip(sandboxKey() === undefined, 'STRIPE_TEST_KEY is not set');

/** The organization of the Checkout and portal scenarios. */
const shared: { id: string; tenant: string; email: string } = { id: '', tenant: '', email: '' };

/** Each test has a page of its own: the owner of the Checkout scenario logs in again. */
async function logInAgain(page: Page, stack: Stack): Promise<void> {
    await logIn(page, stack.app, shared.email);
    await expect(page).not.toHaveURL(`${stack.app.origin}/log-in`);
}

async function billingPage(page: Page, stack: Stack, id: string): Promise<void> {
    await page.goto(`${stack.app.origin}/orgs/${id}/billing`);
    await expect(page.getByRole('heading', { name: 'Billing', level: 1 })).toBeVisible();
}

async function expectCurrentPlan(page: Page, stack: Stack, id: string, plan: string): Promise<void> {
    await until(`the billing page shows ${plan} as the plan`, async () => {
        await billingPage(page, stack, id);
        await expect(page.locator(`[data-plan=${plan}] [data-state=current]`)).toBeVisible({ timeout: 1_000 });
    });
}

/** The frame of a Stripe page that holds `name`: Stripe draws its forms inside an iframe. */
async function frameWith(page: Page, name: string | RegExp): Promise<Frame> {
    let found: Frame | undefined;
    await until(
        `a frame of Stripe's page with "${String(name)}"`,
        async () => {
            for (const frame of page.frames()) {
                if (
                    await frame
                        .getByRole('textbox', { name })
                        .first()
                        .isVisible()
                        .catch(() => false)
                ) {
                    found = frame;
                    return;
                }
            }
            throw new Error('not yet');
        },
        30_000,
    );
    return found as Frame;
}

/** Pays on Stripe's hosted Checkout page with the test card. */
async function payOnCheckout(page: Page): Promise<void> {
    await expect(page).toHaveURL(/^https:\/\/checkout\.stripe\.com\//u, { timeout: 30_000 });
    const form = await frameWith(page, 'Card number');
    const email = form.getByRole('textbox', { name: 'Email' });
    if (await email.isVisible().catch(() => false)) {
        await email.fill('owner@example.test');
    }
    await form.getByRole('textbox', { name: 'Card number' }).fill('4242 4242 4242 4242');
    await form.getByRole('textbox', { name: /^Expiration/u }).fill('12 / 34');
    await form.getByRole('textbox', { name: 'Security code' }).fill('123');
    await form.getByRole('textbox', { name: 'Name on card' }).fill('Ada Example');
    // The address fields follow the country: a US address asks for a ZIP code, once the country is set.
    const country = form.getByRole('combobox', { name: 'Country' });
    if (await country.isVisible().catch(() => false)) {
        await country.selectOption('US');
        await form.getByRole('textbox', { name: /^ZIP/u }).fill('10001');
    }
    const save = form.getByRole('checkbox', { name: /^Save my information/u });
    if (await save.isChecked().catch(() => false)) {
        await save.uncheck();
    }
    await form.getByRole('button', { name: 'Subscribe', exact: true }).click();
}

test('an owner pays on Stripe’s Checkout page; the real events set the plan and the tenant’s quota', async ({
    page,
    stack,
}) => {
    test.setTimeout(240_000);
    const { id, tenant: tenantId, email } = await stack.organizationWithTenant(page, `${PREFIX} checkout`);
    Object.assign(shared, { id, tenant: tenantId, email });
    await billingPage(page, stack, id);
    await page.getByRole('button', { name: `Choose ${SMALL?.title ?? ''}` }).click();
    await payOnCheckout(page);

    await expect(page).toHaveURL(`${stack.app.origin}/orgs/${id}/billing?checkout=done`, { timeout: 60_000 });
    const customer = row(stack, id).stripe_customer_id ?? '';
    expect(customer).toMatch(/^cus_/u);
    made.customers.add(customer);
    await expectCurrentPlan(page, stack, id, 'small');
    const kept = row(stack, id);
    expect(kept.subscription_status).toBe('active');
    expect(kept.stripe_subscription_item_id, 'the item comes with the subscription event').toMatch(/^si_/u);
    expect(kept.paid_until, 'the paid period comes with the subscription event').not.toBeNull();
    made.subscriptions.add(kept.stripe_subscription_id ?? '');
    const subscription = await stripe('GET', `/v1/subscriptions/${kept.stripe_subscription_id ?? ''}`);
    const item = (subscription['items'] as { data: { current_period_end: number }[] }).data[0];
    expect(seconds(kept.paid_until), 'paid_until is the item’s current_period_end').toBe(item?.current_period_end);

    await until('the tenant has the Small plan’s quota', async () => {
        expect((await tenant(stack, tenantId)).hard_bytes).toBe(SMALL?.hardBytes);
    });
    record('checkout', `paid on checkout.stripe.com with 4242; plan small, quota ${String(SMALL?.hardBytes)}`);
});

/**
 * The portal's `subscription_update_confirm` flow needs the portal configuration to allow
 * subscription updates with the plans' prices. Stripe makes the default configuration with the
 * first portal session; this turns updates on in it, once.
 */
async function allowPlanChanges(stack: Stack): Promise<void> {
    const configurations = (await stripe('GET', '/v1/billing_portal/configurations', { is_default: true })) as {
        data: StripeObject[];
    };
    const configuration = configurations.data[0];
    if (configuration === undefined) {
        throw new Error('the sandbox has no default portal configuration');
    }
    const update = (configuration['features'] as { subscription_update: { enabled: boolean } }).subscription_update;
    if (update.enabled) {
        note(`found billing_portal.configuration ${configuration.id} with plan changes on`);
        return;
    }
    const products = await Promise.all(
        Object.values(stack.prices).map(async (price) => {
            const found = await stripe('GET', `/v1/prices/${price}`);
            return { product: String(found['product']), prices: [price] };
        }),
    );
    await stripe('POST', `/v1/billing_portal/configurations/${configuration.id}`, {
        features: {
            subscription_update: {
                enabled: true,
                default_allowed_updates: ['price'],
                proration_behavior: 'create_prorations',
                products,
            },
        },
    });
    note(`updated billing_portal.configuration ${configuration.id}: plan changes on, with the two products`);
}

test('a plan change through the portal’s confirmation: Stripe takes the session and the events set the new quota', async ({
    page,
    stack,
}) => {
    test.setTimeout(240_000);
    expect(shared.id, 'the Checkout scenario made the organization').not.toBe('');
    const { id } = shared;
    await allowPlanChanges(stack);
    await logInAgain(page, stack);

    await billingPage(page, stack, id);
    await page.getByRole('button', { name: `Change to ${LARGE?.title ?? ''}` }).click();
    await expect(page).toHaveURL(/^https:\/\/billing\.stripe\.com\//u, { timeout: 30_000 });
    await page.getByRole('button', { name: /^confirm/iu }).click();
    await expect(page).toHaveURL(`${stack.app.origin}/orgs/${id}/billing?checkout=done`, { timeout: 60_000 });

    await expectCurrentPlan(page, stack, id, 'large');
    await until('the tenant has the Large plan’s quota', async () => {
        expect((await tenant(stack, shared.tenant)).hard_bytes).toBe(LARGE?.hardBytes);
    });
    record('portal', `confirmed the change on billing.stripe.com; plan large, quota ${String(LARGE?.hardBytes)}`);
});

test('deleting the organization cancels its subscription with Stripe first', async ({ page, stack }) => {
    expect(shared.id, 'the Checkout scenario made the organization').not.toBe('');
    const { id } = shared;
    const subscription = row(stack, id).stripe_subscription_id ?? '';
    expect(subscription).toMatch(/^sub_/u);
    const name = `${PREFIX} checkout`;
    await logInAgain(page, stack);
    await page.goto(`${stack.app.origin}/orgs/${id}/deletion`);
    await expect(page).toHaveURL(`${stack.app.origin}/confirm-password`);
    await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
    await page.getByRole('button', { name: 'Confirm' }).click();
    await expect(page).toHaveURL(`${stack.app.origin}/orgs/${id}/deletion`);
    await page.getByLabel("The organization's name").fill(name);
    await page.getByRole('button', { name: 'Delete the organization' }).click();
    await expect(page.getByText(new RegExp(`^${name} is being deleted\\.`, 'u'))).toBeVisible();

    expect((await stripe('GET', `/v1/subscriptions/${subscription}`))['status']).toBe('canceled');
    expect(row(stack, id).status).toBe('deleting');
    expect((await tenant(stack, shared.tenant)).status).toBe('suspended');
    await until('customer.subscription.deleted reaches the hook', () => {
        expect(
            stack.forwarded().some((sent) => sent.type === 'customer.subscription.deleted' && sent.status === 200),
        ).toBe(true);
    });
    made.subscriptions.delete(subscription);
    record(
        'deletion',
        `the app cancelled ${subscription} with Stripe; the organization is deleting, its tenant suspended`,
    );
});

/**
 * A customer on a test clock, linked to the organization by hand (the app makes customers only
 * through Checkout, which has no test clock), with a subscription to Small paid by `card`.
 */
async function clockedSubscription(stack: Stack, id: string, name: string) {
    const now = Math.floor(Date.now() / 1000);
    const clock = await newClock(now, name);
    made.clocks.add(clock.id);
    const customer = await create('/v1/customers', {
        name: `${PREFIX} ${name}`,
        test_clock: clock.id,
        metadata: { ...MARK, organization: id },
    });
    clocked.add(customer.id);
    const linked = stack.db
        .prepare('UPDATE organizations SET stripe_customer_id = ? WHERE public_id = ? AND stripe_customer_id IS NULL')
        .run(customer.id, id);
    expect(linked.changes, 'the clock’s customer is linked to the organization').toBe(1);
    const card = await stripe('POST', '/v1/payment_methods/pm_card_visa/attach', { customer: customer.id });
    await stripe('POST', `/v1/customers/${customer.id}`, {
        invoice_settings: { default_payment_method: String(card['id']) },
    });
    const subscription = await create('/v1/subscriptions', {
        customer: customer.id,
        items: [{ price: stack.prices['small'] }],
        metadata: { ...MARK, organization: id },
    });
    expect(subscription['status']).toBe('active');
    const periodEnd = (subscription['items'] as { data: { current_period_end: number }[] }).data[0]?.current_period_end;
    expect(periodEnd).toBeGreaterThan(now);
    return { clock: clock.id, customer: customer.id, subscription: subscription.id, periodEnd: periodEnd ?? 0 };
}

test('a renewal that fails starts the grace and mails the notice; after it the tenant is suspended, and a payment resumes it', async ({
    page,
    stack,
}) => {
    test.setTimeout(480_000);
    const name = 'grace';
    const { id, tenant: tenantId } = await stack.organizationWithTenant(page, `${PREFIX} ${name}`);
    const clocked = await clockedSubscription(stack, id, name);
    await until('the subscription is active on the organization', () => {
        const kept = row(stack, id);
        expect(kept.subscription_status).toBe('active');
        expect(kept.plan).toBe('small');
    });
    await until('the tenant has the Small plan’s quota', async () => {
        expect((await tenant(stack, tenantId)).hard_bytes).toBe(SMALL?.hardBytes);
    });

    const failing = await stripe('POST', '/v1/payment_methods/pm_card_chargeCustomerFail/attach', {
        customer: clocked.customer,
    });
    await stripe('POST', `/v1/customers/${clocked.customer}`, {
        invoice_settings: { default_payment_method: String(failing['id']) },
    });
    await advanceClock(clocked.clock, clocked.periodEnd + 2 * 60 * 60);

    await until('invoice.payment_failed starts the grace', () => {
        const kept = row(stack, id);
        expect(kept.grace_ends_at).not.toBeNull();
        expect(kept.payment_failed_at).not.toBeNull();
    });
    const failed = row(stack, id);
    const failedAt = seconds(failed.payment_failed_at);
    const graceEnd = seconds(failed.grace_ends_at);
    expect(graceEnd - failedAt, 'seven days of grace from the failure').toBe(7 * DAY);
    const clockTime = Number((await stripe('GET', `/v1/test_helpers/test_clocks/${clocked.clock}`))['frozen_time']);
    record(
        'grace',
        `invoice.payment_failed's created is ${new Date(failedAt * 1000).toISOString()} while the clock is at ${new Date(clockTime * 1000).toISOString()}; grace to ${new Date(graceEnd * 1000).toISOString()}`,
    );
    await until('the payment_failed notice is mailed', () => {
        expect(stack.app.log()).toContain(`A payment of ${PREFIX} ${name} failed`);
    });
    expect((await tenant(stack, tenantId)).status).toBe('active');

    stack.enforceAt(graceEnd - 60 * 60);
    expect((await tenant(stack, tenantId)).status, 'an hour before the grace ends').toBe('active');
    stack.enforceAt(graceEnd + 60 * 60);
    expect((await tenant(stack, tenantId)).status, 'an hour after the grace ends').toBe('suspended');
    expect(row(stack, id).billing_suspended_at).not.toBeNull();
    record('grace', 'billing:enforce an hour before the end: active; an hour after: suspended');

    const subscription = await stripe('GET', `/v1/subscriptions/${clocked.subscription}`);
    const invoice = String(subscription['latest_invoice']);
    const good = await stripe('POST', '/v1/payment_methods/pm_card_visa/attach', { customer: clocked.customer });
    await stripe('POST', `/v1/invoices/${invoice}/pay`, { payment_method: String(good['id']) });

    await until('invoice.paid ends the grace and the tenant is resumed', async () => {
        const kept = row(stack, id);
        expect(kept.grace_ends_at).toBeNull();
        expect(kept.billing_suspended_at).toBeNull();
        expect((await tenant(stack, tenantId)).status).toBe('active');
    });
    record('grace', `paid ${invoice} with pm_card_visa: grace over, tenant resumed`);
});

test('a subscription cancelled at the end of its period: the organization lapses with the right delete_after', async ({
    page,
    stack,
}) => {
    test.setTimeout(480_000);
    const name = 'cancel';
    const { id, tenant: tenantId } = await stack.organizationWithTenant(page, `${PREFIX} ${name}`);
    const clocked = await clockedSubscription(stack, id, name);
    await until('the subscription is active on the organization', () => {
        expect(row(stack, id).subscription_status).toBe('active');
    });
    await stripe('POST', `/v1/subscriptions/${clocked.subscription}`, { cancel_at_period_end: true });
    await advanceClock(clocked.clock, clocked.periodEnd + 2 * 60 * 60);

    await until('customer.subscription.deleted reaches the organization', () => {
        expect(row(stack, id).subscription_status).toBe('canceled');
    });
    const ended = await stripe('GET', `/v1/subscriptions/${clocked.subscription}`);
    const paidUntil = seconds(row(stack, id).paid_until);
    expect(paidUntil, 'paid until the end of the paid period').toBe(clocked.periodEnd);
    expect(ended['ended_at']).toBe(clocked.periodEnd);
    expect((await tenant(stack, tenantId)).status, 'the paid period is over only on the clock').toBe('active');

    stack.enforceAt(paidUntil + 60 * 60);
    const lapsed = row(stack, id);
    expect((await tenant(stack, tenantId)).status).toBe('suspended');
    expect(lapsed.status).toBe('lapsed');
    expect(seconds(lapsed.delete_after), 'delete_after is 31 days after the paid period').toBe(paidUntil + 31 * DAY);
    expect((await tenant(stack, tenantId)).hard_bytes, 'back on the default plan’s quota').toBe(DEFAULT_PLAN.hardBytes);
    record(
        'cancel',
        `deleted at the period's end ${new Date(paidUntil * 1000).toISOString()}; lapsed, delete_after ${String(lapsed.delete_after)}`,
    );
});

/** The paths the app reads in each event type, and where each one was found in the real events. */
function shapeOf(event: StripeObject): string {
    const object = (event['data'] as { object: Record<string, unknown> }).object;
    const has = (value: unknown) => (value === undefined || value === null ? 'absent' : 'present');
    switch (event['type']) {
        case 'checkout.session.completed':
            return [
                `mode=${String(object['mode'])}`,
                `payment_status=${String(object['payment_status'])}`,
                `client_reference_id ${has(object['client_reference_id'])}`,
                `customer ${typeof object['customer']}`,
                `subscription ${typeof object['subscription']}`,
                `metadata.plan ${has((object['metadata'] as Record<string, unknown> | null)?.['plan'])}`,
            ].join(', ');
        case 'customer.subscription.created':
        case 'customer.subscription.updated':
        case 'customer.subscription.deleted': {
            const item = (object['items'] as { data: Record<string, unknown>[] } | undefined)?.data[0];
            return [
                `status=${String(object['status'])}`,
                `current_period_end on the subscription ${has(object['current_period_end'])}`,
                `on the item ${has(item?.['current_period_end'])}`,
                `item.price ${typeof item?.['price']}`,
                `ended_at ${has(object['ended_at'])}`,
            ].join(', ');
        }
        case 'invoice.paid':
        case 'invoice.payment_failed': {
            const parent = object['parent'] as { subscription_details?: { subscription?: unknown } } | null;
            return [
                `subscription on the invoice ${has(object['subscription'])}`,
                `parent.subscription_details.subscription ${typeof parent?.subscription_details?.subscription}`,
                `customer ${typeof object['customer']}`,
            ].join(', ');
        }
        default:
            return '';
    }
}

test('the real events: every one of the handled types reached the hook with a 200, in the pinned version, of the test mode', async ({
    stack,
}) => {
    const ours = new Set(made.customers);
    for (const clock of made.clocks) {
        for (const customer of await stripe('GET', '/v1/customers', { test_clock: clock, limit: 10 }).then((list) =>
            (list['data'] as StripeObject[]).map((found) => found.id),
        )) {
            ours.add(customer);
        }
    }
    const handled: readonly string[] = HANDLED;
    const events = (await eventsSince(startedAt)).filter((event) => {
        if (!handled.includes(String(event['type']))) {
            return false;
        }
        const object = (event['data'] as { object: Record<string, unknown> }).object;
        const customer = object['customer'] ?? (object['object'] === 'customer' ? object['id'] : undefined);
        return typeof customer === 'string' && ours.has(customer);
    });
    expect(events.length, 'the sandbox has the run’s events').toBeGreaterThan(0);
    const forwarded = new Map(stack.forwarded().map((sent) => [sent.id, sent]));
    const shapes = new Map<string, Set<string>>();
    for (const event of events) {
        expect(event['api_version'], `${event.id} in the pinned version`).toBe(API_VERSION);
        expect(event['livemode'], `${event.id} is a test-mode event`).toBe(false);
        const sent = forwarded.get(event.id);
        expect(sent, `${String(event['type'])} ${event.id} was forwarded`).toBeDefined();
        expect(sent?.status, `${String(event['type'])} ${event.id}: the app's answer`).toBe(200);
        const shape = shapeOf(event);
        if (shape !== '') {
            const seen = shapes.get(String(event['type'])) ?? new Set<string>();
            seen.add(shape);
            shapes.set(String(event['type']), seen);
        }
    }
    for (const [type, seen] of shapes) {
        for (const shape of seen) {
            record('shape', `${type}: ${shape}`);
        }
    }
    record('events', `${String(events.length)} events of the run's customers, each forwarded and answered 200`);
    const log = stack.app.log();
    const key = process.env['STRIPE_TEST_KEY'] ?? '';
    expect(key.length).toBeGreaterThanOrEqual(20);
    expect(stack.webhookSecret.length).toBeGreaterThanOrEqual(20);
    expect(log.includes(key), 'the Stripe key is in the app’s log').toBe(false);
    expect(log.includes(stack.webhookSecret), 'the webhook secret is in the app’s log').toBe(false);
});
