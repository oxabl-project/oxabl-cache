import type { Browser, Page } from "@playwright/test";
import { expect, test } from "./support/fixtures.ts";
import { homeUrl } from "./support/flows.ts";
import { addJoinRequest, openCache, seedOwner } from "./support/owner-flows.ts";
import type { World } from "./support/site.ts";

/** How far a line or a box may sit from where the real face puts it, in pixels. */
const BOX_TOLERANCE_PX = 1;

interface Box {
  readonly name: string;
  readonly top: number;
  readonly height: number;
}

/** The fonts a page asks for while it loads, by address, in order of the requests. */
function watchFontRequests(page: Page): string[] {
  const requested: string[] = [];
  page.on("request", (request) => {
    if (request.resourceType() === "font") {
      requested.push(new URL(request.url()).pathname);
    }
  });
  return requested;
}

/** What the page's `<link rel=preload>` tags say, as addresses and the attributes that matter. */
async function preloads(page: Page): Promise<{ paths: string[]; wellFormed: boolean }> {
  return page.evaluate(() => {
    const links = [...document.querySelectorAll<HTMLLinkElement>("link[rel=preload]")];
    return {
      paths: links.map((link) => new URL(link.href).pathname),
      wellFormed: links.every(
        (link) =>
          link.getAttribute("as") === "font" &&
          link.getAttribute("type") === "font/woff2" &&
          link.hasAttribute("crossorigin"),
      ),
    };
  });
}

async function expectFontsPreloadedOnce(page: Page, requested: readonly string[]): Promise<void> {
  const { paths, wellFormed } = await preloads(page);
  expect(wellFormed, "a font preload is as=font, type=font/woff2 and crossorigin").toBe(true);
  expect([...requested].toSorted(), "each font file is fetched once").toEqual(
    [...new Set(requested)].toSorted(),
  );
  expect([...paths].toSorted(), "the page preloads the font files it uses, and no others").toEqual(
    [...new Set(requested)].toSorted(),
  );
}

test("the home page preloads the faces of its first paint, and fetches each once", async ({
  page,
  world,
}) => {
  const requested = watchFontRequests(page);
  await page.goto(homeUrl(world));
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
  await page.evaluate(async () => document.fonts.ready);

  expect(requested).toHaveLength(3);
  await expectFontsPreloadedOnce(page, requested);
});

test("a signed-in page preloads the code face too, and fetches each face once", async ({
  page,
  world,
}) => {
  const requested = watchFontRequests(page);
  await openCache(page, world);
  await expect(page.getByTestId("cache-toml")).toBeVisible();
  await page.evaluate(async () => document.fonts.ready);

  expect(new Set(requested).size).toBe(4);
  await expectFontsPreloadedOnce(page, requested.slice(-4));
});

/** Every box under `<main>` and the bar, as the browser laid it out. */
async function boxesOf(page: Page): Promise<Box[]> {
  return page.evaluate(() =>
    [...document.querySelectorAll("nav *, main *")]
      .filter((node) => node.getClientRects().length > 0)
      .map((node, index) => {
        const rect = node.getBoundingClientRect();
        return {
          name: `${String(index)} ${node.tagName.toLowerCase()}${node.id === "" ? "" : `#${node.id}`}`,
          top: rect.top + window.scrollY,
          height: rect.height,
        };
      }),
  );
}

function ownerWorld(world: World): void {
  addJoinRequest(world, "dave");
  seedOwner(world);
}

/** Opens `address` in a new browser profile that has the tab's storage and no web faces at all. */
async function boxesWithoutFaces(
  browser: Browser,
  session: readonly (readonly [string, string])[],
  address: string,
  width: number,
): Promise<{ boxes: Box[]; loaded: number }> {
  const context = await browser.newContext({ viewport: { width, height: 900 } });
  try {
    await context.addInitScript((entries) => {
      for (const [key, value] of entries) {
        window.sessionStorage.setItem(key, value);
      }
    }, session);
    await context.route(/\.woff2$/u, async (route) => route.abort("blockedbyclient"));
    const page = await context.newPage();
    await page.goto(address);
    await expect(page.getByTestId("cache-toml")).toBeVisible();
    const loaded = await page.evaluate(
      () =>
        [...document.fonts].filter(
          (face) => face.status === "loaded" && !face.family.endsWith("Fallback"),
        ).length,
    );
    return { boxes: await boxesOf(page), loaded };
  } finally {
    await context.close();
  }
}

// Prose at a narrow width can break at another word in another face: an average width cannot match
// every word. So the boxes are compared at widths where the lines hold the same words.
for (const width of [1280, 1920]) {
  test(`the stand-in faces lay the cache page out like the real ones at ${String(width)}px`, async ({
    browser,
    page,
    world,
  }) => {
    ownerWorld(world);
    await page.setViewportSize({ width, height: 900 });
    await openCache(page, world);
    await expect(page.getByTestId("cache-toml")).toBeVisible();
    await page.evaluate(async () => document.fonts.ready);
    const real = await boxesOf(page);
    const session = await page.evaluate(() =>
      Object.entries(window.sessionStorage).map(([key, value]) => [key, String(value)] as const),
    );
    expect(session.length, "the tab holds a session").toBeGreaterThan(0);

    const standIn = await boxesWithoutFaces(browser, session, page.url(), width);

    expect(standIn.loaded, "no web face loaded in the profile without them").toBe(0);
    expect(standIn.boxes.map((box) => box.name)).toEqual(real.map((box) => box.name));
    const moved = real.flatMap((box, index) => {
      const other = standIn.boxes[index];
      const off =
        other === undefined
          ? Number.POSITIVE_INFINITY
          : Math.max(Math.abs(other.top - box.top), Math.abs(other.height - box.height));
      return off > BOX_TOLERANCE_PX ? [`${box.name} by ${off.toFixed(1)}px`] : [];
    });
    expect(moved, "boxes that sit elsewhere in the stand-in faces").toEqual([]);
  });
}
