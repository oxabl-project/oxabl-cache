import { expect, test as base, type Page } from '@playwright/test';
import { startApp, type RunningApp } from './app';

const POLICY_MESSAGE = /content security policy|trusted ?type|trustedscript|refused to|violat/i;

/** Collects every sign that the page broke its own policy, on every document the page loads. */
async function watchPolicy(page: Page): Promise<string[]> {
    const found: string[] = [];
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
    return found;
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
        const found = await watchPolicy(page);
        await use(page);
        expect(found, 'CSP and Trusted Types violations').toEqual([]);
    },
});

export { expect };
