import type { Locator, Page } from '@playwright/test';
import { expect, policyTest as test } from './support/fixtures';
import { openCache, panel, signIn } from './support/flows';

/** The quota the bars are measured against. */
const HARD_BYTES = 1_000_000_000;
/** A new cache's quota, which the worker's other tests see. */
const DEFAULT_HARD_BYTES = 20 * 1024 ** 3;
const CACHE = 'Monorepo main';

type Rgb = readonly [number, number, number];

/** Colour channels are 0 to 255 and the screenshot and the canvas round them differently. */
const CHANNEL_TOLERANCE = 3;
/** The bar is 160px wide with a 1px frame, so a fraction of the used part is a pixel. */
const BAR_OUTER_PX = 160;
const FRAME_PX = 1;
const BAR_MIDDLE_PX = 8;
const BAR_OUTER_HEIGHT_PX = 16;

type Token = '--ink-muted' | '--warn' | '--error' | '--rule-strong';

interface Case {
    readonly name: string;
    readonly live: number;
    readonly pending?: number;
    readonly fill: Token;
    /** The share of the bar that is filled, as a fraction. */
    readonly filled: number;
}

const SHARE = (fraction: number): number => Math.floor(HARD_BYTES * fraction);

const CASES: readonly Case[] = [
    { name: '20% is muted ink', live: SHARE(0.2), fill: '--ink-muted', filled: 0.2 },
    { name: '85% is the warning colour', live: SHARE(0.85), fill: '--warn', filled: 0.85 },
    { name: '100% is the error colour', live: HARD_BYTES, fill: '--error', filled: 1 },
    { name: 'exactly 80% is the warning colour', live: SHARE(0.8), fill: '--warn', filled: 0.8 },
    {
        name: 'one byte under 80% is muted ink',
        live: SHARE(0.8) - 1,
        fill: '--ink-muted',
        filled: 0.8,
    },
    {
        name: 'pending bytes that reach the quota make it the error colour',
        live: SHARE(0.9),
        pending: HARD_BYTES - SHARE(0.9),
        fill: '--error',
        filled: 0.9,
    },
    {
        name: 'pending bytes that do not reach the quota change nothing',
        live: SHARE(0.2),
        pending: SHARE(0.3),
        fill: '--ink-muted',
        filled: 0.2,
    },
];

/** What the browser painted at pixels of the bar (x, y from its top left), as 0 to 255 channels. */
async function paintedAt(page: Page, meter: Locator, points: readonly (readonly [number, number])[]): Promise<Rgb[]> {
    // A table cell can start the bar at a fraction of a pixel. The browser paints the frame on the
    // nearest whole pixel, so the picture starts there too.
    await meter.scrollIntoViewIfNeeded();
    const box = await meter.boundingBox();
    if (box === null) {
        throw new Error('the usage bar is not on the page');
    }
    const clip = { x: Math.round(box.x), y: Math.round(box.y), width: BAR_OUTER_PX, height: BAR_OUTER_HEIGHT_PX };
    const png = (await page.screenshot({ clip })).toString('base64');
    return page.evaluate(
        async ({ data, positions }) => {
            const bytes = Uint8Array.from(atob(data), (char) => char.codePointAt(0) ?? 0);
            const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
            const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
            const context = canvas.getContext('2d');
            if (context === null) {
                throw new Error('no canvas');
            }
            context.drawImage(bitmap, 0, 0);
            return positions.map(([x, y]) => {
                const pixel = context.getImageData(x, y, 1, 1).data;
                return [pixel[0] ?? -1, pixel[1] ?? -1, pixel[2] ?? -1] as const;
            });
        },
        { data: png, positions: points },
    );
}

/** The pixel of the bar's middle line that lies at a fraction of the width inside the frame. */
function atFraction(fraction: number): readonly [number, number] {
    const inner = BAR_OUTER_PX - 2 * FRAME_PX;
    return [FRAME_PX + Math.min(inner - 1, Math.floor(fraction * inner)), BAR_MIDDLE_PX];
}

/** A design token as the browser resolves it for a canvas, in 0 to 255 channels. */
async function tokenColour(page: Page, token: Token): Promise<Rgb> {
    return page.evaluate((name) => {
        const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
        const context = new OffscreenCanvas(1, 1).getContext('2d');
        if (context === null) {
            throw new Error('no canvas');
        }
        context.fillStyle = value;
        context.fillRect(0, 0, 1, 1);
        const pixel = context.getImageData(0, 0, 1, 1).data;
        return [pixel[0] ?? -1, pixel[1] ?? -1, pixel[2] ?? -1] as const;
    }, token);
}

function distance(a: Rgb, b: Rgb): number {
    return Math.max(Math.abs(a[0] - b[0]), Math.abs(a[1] - b[1]), Math.abs(a[2] - b[2]));
}

function describe(colour: Rgb): string {
    return `rgb(${colour.join(', ')})`;
}

async function expectFill(page: Page, meter: Locator, usage: Case): Promise<void> {
    const [first, middle, last, beyond] = await paintedAt(
        page,
        meter,
        [0.02, usage.filled / 2, Math.max(usage.filled - 0.04, 0.02), Math.min(usage.filled + 0.06, 1)].map(
            (fraction) => atFraction(fraction),
        ),
    );
    const want = await tokenColour(page, usage.fill);
    for (const [where, painted] of [
        ['start', first],
        ['middle', middle],
        ['end', last],
    ] as const) {
        const colour = painted ?? [0, 0, 0];
        expect(
            distance(colour, want),
            `the ${where} of the fill is ${describe(want)} (${usage.fill}); the page painted ${describe(colour)}`,
        ).toBeLessThanOrEqual(CHANNEL_TOLERANCE);
    }
    if (usage.filled < 1) {
        const colour = beyond ?? [0, 0, 0];
        expect(
            distance(colour, want),
            `the bar stops at ${String(usage.filled * 100)}%: past it the page paints paper, not ${describe(want)}`,
        ).toBeGreaterThan(CHANNEL_TOLERANCE);
    }
}

/** The usage bar of the cache's row: its track, the 1px box the fill is drawn in. */
function usageBar(page: Page): Locator {
    return page.getByRole('row', { name: new RegExp(CACHE, 'u') }).locator('[data-slot="meter-track"]');
}

/** The usage bar of the cache page's quota panel: its track, the 1px box the fill is drawn in. */
function quotaBar(page: Page): Locator {
    return panel(page, 'Quota and usage').locator('[data-slot="meter-track"]');
}

test.afterEach(({ world }) => {
    world.setUsage(CACHE, { hard: DEFAULT_HARD_BYTES, live: 0, pending: 0 });
});

for (const scheme of ['light', 'dark'] as const) {
    for (const usage of CASES) {
        test(`the list's usage bar: ${usage.name} (${scheme})`, async ({ page, app, world }) => {
            await page.emulateMedia({ colorScheme: scheme });
            world.setUsage(CACHE, { hard: HARD_BYTES, live: usage.live, pending: usage.pending ?? 0 });
            await signIn(page, app, world);
            await expectFill(page, usageBar(page), usage);
        });
    }
}

for (const scheme of ['light', 'dark'] as const) {
    for (const usage of CASES) {
        test(`the cache page's usage bar: ${usage.name} (${scheme})`, async ({ page, app, world }) => {
            await page.emulateMedia({ colorScheme: scheme });
            world.setUsage(CACHE, { hard: HARD_BYTES, live: usage.live, pending: usage.pending ?? 0 });
            await signIn(page, app, world);
            await openCache(page);
            await expectFill(page, quotaBar(page), usage);
        });
    }
}

test('a usage bar keeps its 1px frame and its square corners with a fill in it', async ({ page, app, world }) => {
    world.setUsage(CACHE, { hard: HARD_BYTES, live: SHARE(0.85), pending: 0 });
    await signIn(page, app, world);
    const meter = usageBar(page);
    await expect(meter).toBeVisible();

    const [topLeft, bottomRight, edge] = await paintedAt(page, meter, [
        [0, 0],
        [BAR_OUTER_PX - 1, BAR_OUTER_HEIGHT_PX - 1],
        [BAR_OUTER_PX - 1, BAR_MIDDLE_PX],
    ]);
    const frame = await tokenColour(page, '--rule-strong');
    for (const [where, painted] of [
        ['top left corner', topLeft],
        ['bottom right corner', bottomRight],
        ['right edge', edge],
    ] as const) {
        const colour = painted ?? [0, 0, 0];
        expect(
            distance(colour, frame),
            `the ${where} is the 1px frame (${describe(frame)}); the page painted ${describe(colour)}`,
        ).toBeLessThanOrEqual(CHANNEL_TOLERANCE);
    }
});
