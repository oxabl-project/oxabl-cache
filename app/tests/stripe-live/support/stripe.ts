import { appendFileSync } from 'node:fs';

/**
 * Calls to Stripe's real API with the sandbox key in `STRIPE_TEST_KEY`. The key goes into the
 * `Authorization` header only; no error, log line or file carries it.
 */
const API = 'https://api.stripe.com';

/** The API version the app pins (`STRIPE_API_VERSION` in `src/hosted/billing/stripe.rs`). */
export const API_VERSION = '2026-06-24.dahlia';

/** The prefix of every object's name, and the metadata on each, so a person finds them. */
export const PREFIX = 'oxabl-cache live check';
export const MARK = { oxabl_cache_live_check: 'true' } as const;

export type StripeObject = Record<string, unknown> & { id: string };

/** The key, when it is a sandbox key; the harness never runs against a live account. */
export function sandboxKey(): string | undefined {
    const key = process.env['STRIPE_TEST_KEY'];
    if (key === undefined || key === '') {
        return undefined;
    }
    if (!/^(rk|sk)_test_/u.test(key)) {
        throw new Error('STRIPE_TEST_KEY is not a sandbox key (rk_test_ or sk_test_): the harness stops');
    }
    return key;
}

function key(): string {
    const found = sandboxKey();
    if (found === undefined) {
        throw new Error('STRIPE_TEST_KEY is not set');
    }
    return found;
}

/** Removes the key from a text, should Stripe or a tool ever echo it. */
export function redact(text: string): string {
    const secret = process.env['STRIPE_TEST_KEY'];
    return secret === undefined || secret === '' ? text : text.replaceAll(secret, '[key]');
}

type Param = string | number | boolean | null | undefined | Param[] | { [name: string]: Param };

/** Stripe's form encoding: `a[b][0][c]=…`. */
export function encode(params: Record<string, Param>): URLSearchParams {
    const form = new URLSearchParams();
    const add = (name: string, value: Param) => {
        if (value === undefined || value === null) {
            return;
        }
        if (Array.isArray(value)) {
            value.forEach((item, index) => add(`${name}[${String(index)}]`, item));
        } else if (typeof value === 'object') {
            for (const [inner, item] of Object.entries(value)) {
                add(`${name}[${inner}]`, item);
            }
        } else {
            form.append(name, String(value));
        }
    };
    for (const [name, value] of Object.entries(params)) {
        add(name, value);
    }
    return form;
}

/** Where the harness writes each Stripe object it creates and deletes, one line each. */
let ledger: string | undefined;

export function setLedger(file: string): void {
    ledger = file;
}

export function note(line: string): void {
    if (ledger !== undefined) {
        appendFileSync(ledger, `${line}\n`);
    }
}

export class StripeRefused extends Error {
    readonly status: number;
    readonly body: Record<string, unknown>;

    constructor(status: number, body: Record<string, unknown>, what: string) {
        super(redact(`${what} answered ${String(status)}: ${JSON.stringify(body)}`));
        this.status = status;
        this.body = body;
    }
}

/** One call to Stripe's API, with the pinned version. */
export async function stripe(
    method: 'GET' | 'POST' | 'DELETE',
    path: string,
    params: Record<string, Param> = {},
): Promise<Record<string, unknown>> {
    const form = encode(params);
    const url = method === 'POST' || form.size === 0 ? `${API}${path}` : `${API}${path}?${form.toString()}`;
    const headers = { authorization: `Bearer ${key()}`, 'stripe-version': API_VERSION };
    const response =
        method === 'POST'
            ? await fetch(url, {
                  method: 'POST',
                  headers: { ...headers, 'content-type': 'application/x-www-form-urlencoded' },
                  body: form.toString(),
              })
            : await fetch(url, { method, headers });
    const body = (await response.json()) as Record<string, unknown>;
    if (!response.ok) {
        throw new StripeRefused(response.status, body, `${method} ${path}`);
    }
    return body;
}

/** Creates an object and writes it to the ledger. */
export async function create(path: string, params: Record<string, Param>): Promise<StripeObject> {
    const made = (await stripe('POST', path, params)) as StripeObject;
    note(`created ${String(made['object'])} ${made.id}`);
    return made;
}

/** Every object of a list, following `has_more`. */
export async function all(path: string, params: Record<string, Param> = {}): Promise<StripeObject[]> {
    const found: StripeObject[] = [];
    let after: string | undefined;
    for (let page = 0; page < 50; page += 1) {
        const list = (await stripe('GET', path, { limit: 100, ...params, starting_after: after })) as {
            data: StripeObject[];
            has_more: boolean;
        };
        found.push(...list.data);
        if (!list.has_more || list.data.length === 0) {
            return found;
        }
        after = list.data.at(-1)?.id;
    }
    throw new Error(`${path}: more than 50 pages`);
}

/** One sandbox plan: a product with one monthly price. */
export interface SandboxPlan {
    readonly name: string;
    readonly title: string;
    readonly amount: number;
    readonly hardBytes: number;
}

export const SANDBOX_PLANS: readonly SandboxPlan[] = [
    { name: 'small', title: 'Small', amount: 500, hardBytes: 2 * 1024 ** 3 },
    { name: 'large', title: 'Large', amount: 2000, hardBytes: 50 * 1024 ** 3 },
];

/** The default plan of the run: no price. */
export const DEFAULT_PLAN = { name: 'starter', title: 'Starter', hardBytes: 1024 ** 3 } as const;

/**
 * The sandbox's products and prices for the plans: found by their metadata first, created only
 * when missing, and left for later runs. Returns each plan's price id.
 */
export async function ensurePrices(): Promise<Record<string, string>> {
    const products = await all('/v1/products', { active: true });
    const prices: Record<string, string> = {};
    for (const plan of SANDBOX_PLANS) {
        let product = products.find(
            (found) =>
                (found['metadata'] as Record<string, string>)['oxabl_cache_live_check'] === 'true' &&
                (found['metadata'] as Record<string, string>)['plan'] === plan.name,
        );
        if (product === undefined) {
            product = await create('/v1/products', {
                name: `${PREFIX} ${plan.title}`,
                metadata: { ...MARK, plan: plan.name },
            });
        } else {
            note(`found product ${product.id}`);
        }
        const existing = (await all('/v1/prices', { product: product.id, active: true, type: 'recurring' })).find(
            (price) =>
                (price['recurring'] as { interval: string }).interval === 'month' &&
                price['unit_amount'] === plan.amount &&
                price['currency'] === 'usd',
        );
        if (existing === undefined) {
            const price = await create('/v1/prices', {
                product: product.id,
                currency: 'usd',
                unit_amount: plan.amount,
                recurring: { interval: 'month' },
                nickname: `${PREFIX} ${plan.title} monthly`,
                metadata: { ...MARK, plan: plan.name },
            });
            prices[plan.name] = price.id;
        } else {
            note(`found price ${existing.id}`);
            prices[plan.name] = existing.id;
        }
    }
    return prices;
}

/** `BILLING_PLANS` for the run: the default plan and the two sandbox plans with their prices. */
export function billingPlans(prices: Record<string, string>): string {
    const gib = 1024 ** 3;
    return JSON.stringify([
        {
            name: DEFAULT_PLAN.name,
            title: DEFAULT_PLAN.title,
            hard_bytes: DEFAULT_PLAN.hardBytes,
            egress_bytes: 10 * gib,
            rate: 10,
            burst: 20,
        },
        ...SANDBOX_PLANS.map((plan) => ({
            name: plan.name,
            title: plan.title,
            price: prices[plan.name],
            price_label: `${String(plan.amount / 100)} USD a month`,
            hard_bytes: plan.hardBytes,
            egress_bytes: 10 * plan.hardBytes,
            rate: plan.amount / 50,
            burst: plan.amount / 25,
        })),
    ]);
}

/** A test clock, frozen at `at` (Unix seconds). Deleting it deletes its customers. */
export async function newClock(at: number, name: string): Promise<StripeObject> {
    return create('/v1/test_helpers/test_clocks', { frozen_time: at, name: `${PREFIX} ${name}` });
}

/** Moves the clock to `to` and waits until Stripe has run everything up to it. */
export async function advanceClock(clock: string, to: number): Promise<void> {
    await stripe('POST', `/v1/test_helpers/test_clocks/${clock}/advance`, { frozen_time: to });
    for (let tries = 0; tries < 120; tries += 1) {
        const state = await stripe('GET', `/v1/test_helpers/test_clocks/${clock}`);
        if (state['status'] === 'ready') {
            return;
        }
        if (state['status'] === 'internal_failure') {
            throw new Error(`test clock ${clock} failed to advance`);
        }
        await new Promise((resolve) => setTimeout(resolve, 2_000));
    }
    throw new Error(`test clock ${clock} did not advance in four minutes`);
}

/** The events of the sandbox since `since` (Unix seconds), oldest first. */
export async function eventsSince(since: number): Promise<StripeObject[]> {
    return (await all('/v1/events', { created: { gte: since } })).reverse();
}
