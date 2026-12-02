import type { Page } from '@playwright/test';
import { expect, policyTest, test } from './support/fixtures';
import type { RunningApp } from './support/app';
import type { World } from './support/world';
import { signIn, signInUrl } from './support/flows';
import { signInWith } from './support/members';
import { cumulative, describeShifts, readShifts, recordShifts, slowNetwork } from './support/load';

/**
 * A page that scores more than this on a first load is moving under the reader's eyes. Browsers
 * call 0.1 good. The pages score 0 now, and a late line of text above a list scored 0.003, so the
 * bound sits below that.
 */
const SHIFT_SCORE_MAX = 0.001;

const VIEWPORTS = [
    { name: '1280px', width: 1280, height: 800 },
    { name: '390px', width: 390, height: 844 },
] as const;

interface Scenario {
    readonly name: string;
    /** Sets the tab up, on a fast network, and returns the address to load slowly. */
    readonly prepare: (page: Page, app: RunningApp, world: World) => Promise<string> | string;
    /** What shows once the page is done. */
    readonly ready: (page: Page) => Promise<void>;
}

const SCENARIOS: readonly Scenario[] = [
    {
        name: 'home',
        prepare: (_page, app) => app.origin,
        ready: async (page) => expect(page.getByRole('heading', { name: 'oxabl-cache' })).toBeVisible(),
    },
    {
        name: 'sign-in',
        prepare: (_page, app, world) => signInUrl(app, world),
        ready: async (page) => expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible(),
    },
    {
        name: 'caches, signed in',
        prepare: async (page, app, world) => {
            await signIn(page, app, world);
            return `${app.origin}/caches`;
        },
        ready: async (page) => expect(page.getByRole('rowheader', { name: 'Monorepo main' })).toBeVisible(),
    },
    {
        name: 'cache, signed in as a reader',
        prepare: async (page, app, world) => {
            await signIn(page, app, world);
            return `${app.origin}/caches/${world.caches['Monorepo main']}`;
        },
        ready: async (page) => expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible(),
    },
    {
        name: 'cache, signed in as a tenant admin and owner',
        prepare: async (page, app, world) => {
            const main = world.caches['Monorepo main'];
            await signInWith(page, app, world, [
                { cache: null, scopes: ['tenant:admin'] },
                { cache: main, scopes: ['read', 'cache:admin'] },
            ]);
            return `${app.origin}/caches/${main}`;
        },
        ready: async (page) => expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible(),
    },
    {
        name: 'error',
        prepare: (_page, app) => `${app.origin}/nothing-here`,
        ready: async (page) => expect(page.getByText('404')).toBeVisible(),
    },
];

for (const viewport of VIEWPORTS) {
    for (const scenario of SCENARIOS) {
        policyTest(
            `the ${scenario.name} page does not move while it loads at ${viewport.name}`,
            async ({ page, app, world }) => {
                await page.setViewportSize({ width: viewport.width, height: viewport.height });
                await recordShifts(page);
                const address = await scenario.prepare(page, app, world);
                await slowNetwork(page);
                await page.goto(address);
                await scenario.ready(page);

                const shifts = await readShifts(page);
                test.info().annotations.push({
                    type: 'layout-shift',
                    description: `${cumulative(shifts).toFixed(4)} ${describeShifts(shifts)}`,
                });
                expect(cumulative(shifts), `layout shift on first load: ${describeShifts(shifts)}`).toBeLessThanOrEqual(
                    SHIFT_SCORE_MAX,
                );
            },
        );
    }
}
