import { expect, test as base, type Page } from '@playwright/test';
import { startApp, type RunningApp } from './app';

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
    app: RunningApp;
}

export const test = base.extend<object, WorkerFixtures>({
    app: [
        async ({ browserName: _browser }, use) => {
            const app = await startApp();
            await use(app);
            await app.stop();
        },
        { scope: 'worker' },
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
