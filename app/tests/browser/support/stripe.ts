import { createHmac, randomBytes } from 'node:crypto';
import { createServer, type IncomingMessage } from 'node:http';

/**
 * A Stripe for the browser tests, at the address `STRIPE_API_BASE` names: it makes customers,
 * Checkout sessions and portal sessions as Stripe's API answers them, records each call, and
 * serves a page at each session's address, where the browser lands. It signs webhook events with
 * the endpoint's secret, as Stripe does.
 */
export interface FakeStripe {
    readonly url: string;
    readonly calls: readonly StripeCall[];
    /** `t=…,v1=…` for `body`, signed now with `secret`. */
    readonly sign: (secret: string, body: string) => string;
    /** The next API call is refused, with a message that names the key it was sent, as Stripe's can. */
    readonly refuseNext: () => void;
    /** The webhook endpoints `GET /v1/webhook_endpoints` lists from now on. */
    readonly setEndpoints: (endpoints: readonly unknown[]) => void;
    readonly stop: () => Promise<void>;
}

export interface StripeCall {
    readonly method: string;
    readonly path: string;
    readonly authorization: string;
    readonly idempotencyKey: string;
    readonly form: URLSearchParams;
}

/** The account's default API version, which Stripe names in `Stripe-Version` when a request names none. */
export const DEFAULT_API_VERSION = '2026-06-24.dahlia';
const PORTAL_PRODUCTS_EXPANSION = 'data.features.subscription_update.products';

/** The deployment's plans in the browser tests. */
export const PLANS = JSON.stringify([
    { name: 'starter', title: 'Starter', hard_bytes: 1073741824, egress_bytes: 10737418240, rate: 10, burst: 20 },
    {
        name: 'team',
        title: 'Team',
        price: 'price_browserTeam',
        price_label: '20 USD a month',
        hard_bytes: 53687091200,
        egress_bytes: 536870912000,
        rate: 50,
        burst: 100,
    },
]);

async function formOf(request: IncomingMessage): Promise<URLSearchParams> {
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
        chunks.push(chunk as Buffer);
    }
    return new URLSearchParams(Buffer.concat(chunks).toString('utf8'));
}

export async function startStripe(): Promise<FakeStripe> {
    const calls: StripeCall[] = [];
    let origin = '';
    let refuse = false;
    let endpoints: readonly unknown[] = [];
    const server = createServer((request, response) => {
        const url = new URL(request.url ?? '/', 'http://stripe.test');
        void (async () => {
            if (request.method === 'GET' && /^\/(checkout|portal)\//u.test(url.pathname)) {
                response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
                response.end('<!doctype html><title>Fake Stripe</title><h1>Fake Stripe</h1>');
                return;
            }
            if (!url.pathname.startsWith('/v1/')) {
                response.writeHead(404);
                response.end();
                return;
            }
            const form = await formOf(request);
            calls.push({
                method: request.method ?? '',
                path: url.pathname,
                authorization: request.headers.authorization ?? '',
                idempotencyKey: String(request.headers['idempotency-key'] ?? ''),
                form,
            });
            if (refuse) {
                refuse = false;
                response.writeHead(400, { 'content-type': 'application/json' });
                response.end(
                    JSON.stringify({
                        error: {
                            type: 'invalid_request_error',
                            code: 'parameter_invalid',
                            message: `Refused for the key ${request.headers.authorization ?? ''}`,
                        },
                    }),
                );
                return;
            }
            const id = randomBytes(8).toString('hex');
            const json = (body: unknown): void => {
                response.writeHead(200, { 'content-type': 'application/json' });
                response.end(JSON.stringify(body));
            };
            if (url.pathname === '/v1/customers') {
                json({ id: `cus_browser${id}`, object: 'customer' });
            } else if (url.pathname === '/v1/checkout/sessions') {
                json({ id: `cs_test_${id}`, object: 'checkout.session', url: `${origin}/checkout/cs_test_${id}` });
            } else if (request.method === 'GET' && url.pathname === '/v1/webhook_endpoints') {
                response.writeHead(200, {
                    'content-type': 'application/json',
                    'stripe-version': String(request.headers['stripe-version'] ?? DEFAULT_API_VERSION),
                });
                response.end(JSON.stringify({ object: 'list', data: endpoints, has_more: false }));
            } else if (request.method === 'GET' && url.pathname === '/v1/billing_portal/configurations') {
                json({
                    object: 'list',
                    has_more: false,
                    data: [
                        {
                            id: 'bpc_browser',
                            object: 'billing_portal.configuration',
                            is_default: true,
                            features: {
                                subscription_update: {
                                    enabled: true,
                                    // Stripe leaves the products out unless the request expands them.
                                    ...(url.searchParams.getAll('expand[]').includes(PORTAL_PRODUCTS_EXPANSION)
                                        ? { products: [{ product: 'prod_browserTeam', prices: ['price_browserTeam'] }] }
                                        : {}),
                                },
                            },
                        },
                    ],
                });
            } else if (url.pathname === '/v1/billing_portal/sessions') {
                json({ id: `bps_${id}`, object: 'billing_portal.session', url: `${origin}/portal/bps_${id}` });
            } else {
                response.writeHead(404, { 'content-type': 'application/json' });
                response.end(JSON.stringify({ error: { type: 'invalid_request_error', code: 'resource_missing' } }));
            }
        })();
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    const address = server.address();
    origin = `http://127.0.0.1:${String(typeof address === 'object' && address !== null ? address.port : 0)}`;

    return {
        url: origin,
        calls,
        sign: (secret, body) => {
            const t = Math.floor(Date.now() / 1000);
            const v1 = createHmac('sha256', secret)
                .update(`${String(t)}.${body}`)
                .digest('hex');
            return `t=${String(t)},v1=${v1}`;
        },
        refuseNext: () => {
            refuse = true;
        },
        setEndpoints: (listed) => {
            endpoints = listed;
        },
        stop: () => new Promise((resolve) => server.close(() => resolve())),
    };
}
