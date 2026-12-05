import { expect, test as base, type Page } from '@playwright/test';
import { startApp, type RunningApp } from './app';
import { startGitHub, type FakeGitHub } from './github';
import { PLANS, startStripe, type FakeStripe } from './stripe';
import { startWorld, type World } from './world';

const POLICY_MESSAGE = /content security policy|trusted ?type|trustedscript|refused to|violat/i;
const STATIC_POLICY = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'";

interface PolicyWatch {
    readonly violations: string[];
    readonly assertStaticPolicies: () => void;
}

/** Collects every sign that the page broke its own policy, on every document the page loads. */
async function watchPolicy(page: Page): Promise<PolicyWatch> {
    const found: string[] = [];
    const staticPolicies = new Map<string, string | undefined>();
    const workers = new Set<string>();
    const wasm: string[] = [];

    await page.exposeFunction('reportViolation', (description: string) =>
        found.push(`securitypolicyviolation: ${description}`),
    );
    await page.addInitScript(() => {
        document.addEventListener('securitypolicyviolation', (event) => {
            const report = (window as unknown as { reportViolation: (text: string) => void }).reportViolation;
            report(`${event.effectiveDirective} blocked ${event.blockedURI || 'inline'} (${event.sample})`);
        });
    });
    page.on('console', (message) => {
        if (POLICY_MESSAGE.test(message.text())) {
            found.push(`console ${message.type()}: ${message.text()}`);
        }
    });
    page.on('pageerror', (error) => found.push(`page error: ${error.message}`));
    page.on('requestfailed', (request) => {
        if (/BLOCKED_BY_CSP/.test(request.failure()?.errorText ?? '')) {
            found.push(`request blocked by CSP: ${request.url()}`);
        }
    });
    page.on('worker', (worker) => workers.add(worker.url()));
    page.on('response', (response) => {
        const url = response.url();
        if (url.includes('/build/')) {
            staticPolicies.set(url, response.headers()['content-security-policy']);
        }
        if (new URL(url).pathname.endsWith('.wasm')) {
            wasm.push(url);
        }
    });

    return {
        violations: found,
        assertStaticPolicies: () => {
            for (const url of workers) {
                expect(staticPolicies.has(url), `the worker script response was observed: ${url}`).toBe(true);
                expect(staticPolicies.get(url), `the worker script's policy: ${url}`).toBe(STATIC_POLICY);
            }
            for (const url of wasm) {
                expect(staticPolicies.has(url), `the WebAssembly response was observed: ${url}`).toBe(true);
                expect(staticPolicies.get(url), `the WebAssembly response's policy: ${url}`).toBe(STATIC_POLICY);
            }
        },
    };
}

interface WorkerFixtures {
    world: World;
    app: RunningApp;
    github: FakeGitHub;
    stripe: FakeStripe;
    /** The hosted service, with its accounts, GitHub as its one provider, and billing against the fake Stripe. */
    hostedApp: RunningApp;
    /** A self-hosted install with the operator console on, for the world tenant's administrators. */
    consoleApp: RunningApp;
}

const GITHUB_CLIENT_ID = 'browser-github-client';
const GITHUB_CLIENT_SECRET = 'browser-github-secret';
/** Stripe's secret key and the webhook's signing secret in the browser tests: no page or log line may carry either. */
export const STRIPE_SECRET_KEY = 'sk_test_fake-browser-suite-key-no-page-carries';
export const STRIPE_WEBHOOK_SECRET = 'whsec_fake-browser-suite-signing-secret';

interface TestFixtures {
    /**
     * After each test, the tenant signs in with its default client id again, and the identity
     * provider signs in with the nonce the browser sent, unless a test says otherwise.
     */
    idpReset: void;
}

export const test = base.extend<TestFixtures, WorkerFixtures>({
    world: [
        async ({ browserName: _browser }, use, workerInfo) => {
            const world = await startWorld(workerInfo.parallelIndex);
            await use(world);
            await world.stop();
        },
        { scope: 'worker' },
    ],
    app: [
        async ({ world }, use) => {
            const app = await startApp(world.server);
            await use(app);
            await app.stop();
        },
        { scope: 'worker' },
    ],
    github: [
        async ({ browserName: _browser }, use) => {
            const github = await startGitHub(GITHUB_CLIENT_ID, GITHUB_CLIENT_SECRET);
            await use(github);
            await github.stop();
        },
        { scope: 'worker' },
    ],
    stripe: [
        async ({ browserName: _browser }, use) => {
            const stripe = await startStripe();
            await use(stripe);
            await stripe.stop();
        },
        { scope: 'worker' },
    ],
    hostedApp: [
        async ({ world, github, stripe }, use) => {
            const app = await startApp(world.server, {
                hosted: true,
                env: {
                    OXABL_OPERATOR_TOKEN: world.appOperatorToken,
                    GITHUB_URL: github.url,
                    GITHUB_CLIENT_ID,
                    GITHUB_CLIENT_SECRET,
                    STRIPE_SECRET_KEY,
                    STRIPE_WEBHOOK_SECRET,
                    STRIPE_API_BASE: stripe.url,
                    BILLING_PLANS: PLANS,
                    OPERATOR_CONSOLE: 'true',
                },
            });
            await use(app);
            await app.stop();
        },
        { scope: 'worker' },
    ],
    consoleApp: [
        async ({ world }, use) => {
            const app = await startApp(world.server, {
                env: {
                    OPERATOR_CONSOLE: 'true',
                    OPERATOR_TENANT: world.tenant,
                    OXABL_OPERATOR_TOKEN: world.appOperatorToken,
                },
            });
            await use(app);
            await app.stop();
        },
        { scope: 'worker' },
    ],
    idpReset: [
        async ({ world }, use) => {
            await use();
            await world.restoreSignIn();
            await world.idp.signInWith('echo');
        },
        { auto: true },
    ],
});

/** The same test, with a page that fails the test on any CSP or Trusted Types violation. */
export const policyTest = test.extend({
    page: async ({ page }, use) => {
        const watch = await watchPolicy(page);
        await use(page);
        expect(watch.violations, 'CSP and Trusted Types violations').toEqual([]);
        watch.assertStaticPolicies();
    },
});

export { expect };
