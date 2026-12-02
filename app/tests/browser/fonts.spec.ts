import type { Browser, BrowserContext, Page } from '@playwright/test';
import { expect, policyTest, test } from './support/fixtures';
import { signIn } from './support/flows';

/** How far a line or a box may sit from where the real face puts it, in pixels. */
const BOX_TOLERANCE_PX = 1;
/** The fallback numbers are measured at weight 400, so a medium-weight heading may differ a little more in width. */
const WIDTH_TOLERANCE_PX = 2;

interface Box {
    readonly name: string;
    readonly top: number;
    readonly height: number;
    readonly width: number;
}

/** The fonts a page asks for while it loads, by address, in order of the requests. */
function watchFontRequests(page: Page): string[] {
    const requested: string[] = [];
    page.on('request', (request) => {
        if (request.resourceType() === 'font') {
            requested.push(new URL(request.url()).pathname);
        }
    });
    return requested;
}

/** What the page's `<link rel=preload>` tags say, as addresses and the attributes that matter. */
async function preloads(page: Page): Promise<{ paths: string[]; wellFormed: boolean }> {
    return page.evaluate(() => {
        const links = [...document.querySelectorAll<HTMLLinkElement>('link[rel=preload]')];
        return {
            paths: links.map((link) => new URL(link.href).pathname),
            wellFormed: links.every(
                (link) =>
                    link.getAttribute('as') === 'font' &&
                    link.getAttribute('type') === 'font/woff2' &&
                    link.hasAttribute('crossorigin'),
            ),
        };
    });
}

async function expectFontsPreloadedOnce(page: Page, requested: readonly string[]): Promise<void> {
    const { paths, wellFormed } = await preloads(page);
    expect(wellFormed, 'a font preload is as=font, type=font/woff2 and crossorigin').toBe(true);
    expect([...requested].toSorted(), 'each font file is fetched once').toEqual([...new Set(requested)].toSorted());
    expect([...paths].toSorted(), 'the page preloads the font files it uses, and no others').toEqual(
        [...new Set(requested)].toSorted(),
    );
}

policyTest('the home page preloads the faces of its first paint, and fetches each once', async ({ page, app }) => {
    const requested = watchFontRequests(page);
    await page.goto(app.origin);
    await expect(page.getByRole('heading', { name: 'oxabl-cache' })).toBeVisible();
    await page.evaluate(async () => document.fonts.ready);

    expect(
        requested.map((path) => path.slice(path.lastIndexOf('/') + 1)).toSorted((a, b) => a.localeCompare(b)),
    ).toEqual([
        'ibm-plex-sans-latin-wght-normal.woff2',
        'martian-mono-chrome.woff2',
        'michroma-latin-400-normal.woff2',
    ]);
    await expectFontsPreloadedOnce(page, requested);
});

policyTest('a signed-in page preloads the code face too, and fetches each face once', async ({ page, app, world }) => {
    await signIn(page, app, world);
    const requested = watchFontRequests(page);
    await page.reload();
    await expect(page.locator('main code').first()).toBeVisible();
    await page.evaluate(async () => document.fonts.ready);

    expect(new Set(requested).size).toBe(4);
    await expectFontsPreloadedOnce(page, requested);
});

/** Every box under `<main>` and the bar, as the browser laid it out. */
async function boxesOf(page: Page): Promise<Box[]> {
    return page.evaluate(() =>
        [...document.querySelectorAll('nav *, main *')]
            .filter((node) => node.getClientRects().length > 0)
            .map((node, index) => {
                const rect = node.getBoundingClientRect();
                return {
                    // ui-sdk numbers its generated ids in the order a page mounts them, which differs between loads.
                    name: `${String(index)} ${node.tagName.toLowerCase()}${node.id === '' || node.id.startsWith('ui-sdk-') ? '' : `#${node.id}`}`,
                    top: rect.top + window.scrollY,
                    height: rect.height,
                    width: rect.width,
                };
            }),
    );
}

/** Opens `address` in a new browser profile that has the tab's cookies and no web faces at all. */
async function boxesWithoutFaces(
    browser: Browser,
    storageState: Awaited<ReturnType<BrowserContext['storageState']>>,
    address: string,
    width: number,
): Promise<{ boxes: Box[]; loaded: number }> {
    const context = await browser.newContext({ viewport: { width, height: 900 }, storageState });
    try {
        await context.route(/\.woff2$/u, async (route) => route.abort('blockedbyclient'));
        const page = await context.newPage();
        await page.goto(address);
        await expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible();
        const loaded = await page.evaluate(
            () =>
                [...document.fonts].filter((face) => face.status === 'loaded' && !face.family.endsWith('Fallback'))
                    .length,
        );
        return { boxes: await boxesOf(page), loaded };
    } finally {
        await context.close();
    }
}

// Prose at a narrow width can break at another word in another face: an average width cannot match
// every word. So the boxes are compared at widths where the lines hold the same words.
for (const width of [1280, 1920]) {
    test(`the stand-in faces lay the caches page out like the real ones at ${String(width)}px`, async ({
        browser,
        page,
        app,
        world,
    }) => {
        await page.setViewportSize({ width, height: 900 });
        await signIn(page, app, world);
        await expect(page.getByRole('status').filter({ hasText: 'Ready' })).toBeVisible();
        await page.evaluate(async () => document.fonts.ready);
        const real = await boxesOf(page);
        const storageState = await page.context().storageState();
        expect(storageState.cookies.length, 'the tab holds a session').toBeGreaterThan(0);

        const standIn = await boxesWithoutFaces(browser, storageState, page.url(), width);

        expect(standIn.loaded, 'no web face loaded in the profile without them').toBe(0);
        expect(standIn.boxes.map((box) => box.name)).toEqual(real.map((box) => box.name));
        const moved = real.flatMap((box, index) => {
            const other = standIn.boxes[index];
            if (other === undefined) {
                return [`${box.name} is missing`];
            }
            const vertical = Math.max(Math.abs(other.top - box.top), Math.abs(other.height - box.height));
            const horizontal = Math.abs(other.width - box.width);
            return vertical > BOX_TOLERANCE_PX || horizontal > WIDTH_TOLERANCE_PX
                ? [`${box.name} by ${Math.max(vertical, horizontal).toFixed(1)}px`]
                : [];
        });
        expect(moved, 'boxes that sit elsewhere in the stand-in faces').toEqual([]);
    });
}

interface PlatformFont {
    readonly familyName: string;
    readonly isCustomFont: boolean;
}

/** The fonts the browser actually painted a node with, not the ones the stylesheet asked for. */
async function paintedFonts(page: Page, selector: string): Promise<PlatformFont[]> {
    const session = await page.context().newCDPSession(page);
    try {
        await session.send('DOM.enable');
        await session.send('CSS.enable');
        const { root } = await session.send('DOM.getDocument', { depth: 0 });
        const { nodeId } = await session.send('DOM.querySelector', { nodeId: root.nodeId, selector });
        expect(nodeId, `${selector} is in the page`).toBeGreaterThan(0);
        const { fonts } = await session.send('CSS.getPlatformFontsForNode', { nodeId });
        return fonts;
    } finally {
        await session.detach();
    }
}

const PROBES = {
    prose: 'main p',
    code: 'main code, main pre',
    chrome: 'nav [data-theme-control] button, main [data-slot=field-label], main [data-slot=button]',
};

async function familiesOf(page: Page, selector: string): Promise<string[]> {
    return page.evaluate(
        (probe) => [...document.querySelectorAll(probe)].map((node) => getComputedStyle(node).fontFamily),
        selector,
    );
}

const FACES: readonly (readonly [string, string, RegExp])[] = [
    ['the wordmark', 'nav .font-wordmark', /Michroma/u],
    ['a chrome label', 'nav [data-theme-control] button', /Martian Mono/u],
    ['body text', 'main p', /IBM Plex Sans/u],
    ['a code element', 'main code', /IBM Plex Mono/u],
];

test('the built pages paint the wordmark, chrome, prose and code in the four faces', async ({ page, app, world }) => {
    await signIn(page, app, world);
    await page.evaluate(async () => document.fonts.ready);

    const painted = await Promise.all(FACES.map(async ([, selector]) => paintedFonts(page, selector)));
    for (const [index, [what, , family]] of FACES.entries()) {
        const fonts = painted[index] ?? [];
        expect(
            fonts.map((font) => font.familyName),
            `${what} is painted with ${String(family)}`,
        ).toEqual([expect.stringMatching(family)]);
        expect(
            fonts.every((font) => font.isCustomFont),
            `${what} uses the shipped webfont, not a system one`,
        ).toBe(true);
    }
});

test('Martian Mono stays out of prose and code, and Plex Mono out of chrome', async ({ page, app, world }) => {
    await signIn(page, app, world);

    const prose = await familiesOf(page, PROBES.prose);
    const code = await familiesOf(page, PROBES.code);
    const chrome = await familiesOf(page, PROBES.chrome);
    expect(prose.length).toBeGreaterThan(0);
    expect(code.length).toBeGreaterThan(0);
    expect(chrome.length).toBeGreaterThan(0);
    for (const family of [...prose, ...code]) {
        expect(family).not.toContain('Martian Mono');
    }
    for (const family of chrome) {
        expect(family).toContain('Martian Mono');
        expect(family).not.toContain('IBM Plex Mono');
    }
});
