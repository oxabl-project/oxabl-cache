import type { Page } from "@playwright/test";
import { expect, test } from "./support/fixtures.ts";
import { openSignInSettings, signIn } from "./support/flows.ts";
import { addJoinRequest, openCache, seedOwner, unlock } from "./support/owner-flows.ts";
import type { World } from "./support/site.ts";

const SIZES_PX = new Set(["12px", "14px", "17px", "24px"]);
const WEIGHTS = new Set(["400", "500"]);
const CHROMA_MAX = 0.02;
/** Elements that carry signal colour: a failed check, a verified or rejected sign-in. */
const SIGNAL = ".notice.error, .verdict-ok, .verdict-error";

interface Finding {
  readonly element: string;
  readonly problem: string;
}

interface Measured {
  readonly element: string;
  readonly signal: boolean;
  readonly hidden: boolean;
  readonly radii: Readonly<Record<string, string>>;
  readonly boxShadow: string;
  readonly fontSize: string;
  readonly fontWeight: string;
  readonly colors: Readonly<Record<string, string>>;
}

const RADIUS_PROPERTIES = [
  "border-top-left-radius",
  "border-top-right-radius",
  "border-bottom-left-radius",
  "border-bottom-right-radius",
];
const COLOR_PROPERTIES = ["color", "background-color", "border-top-color", "outline-color"];

/** What the browser computed for every element under `<body>`. */
async function measureBody(page: Page): Promise<Measured[]> {
  return page.evaluate(
    ({ radiusProperties, colorProperties, signal }) =>
      [...document.body.querySelectorAll("*")]
        .filter((node) => !["SCRIPT", "STYLE", "NOSCRIPT"].includes(node.tagName))
        .map((node) => {
          const style = getComputedStyle(node);
          const classes = node.getAttribute("class") ?? "";
          return {
            element: `${node.tagName.toLowerCase()}${classes === "" ? "" : `.${classes}`}`,
            signal: node.closest(signal) !== null,
            hidden: style.display === "none",
            radii: Object.fromEntries(
              radiusProperties.map((property) => [property, style.getPropertyValue(property)]),
            ),
            boxShadow: style.boxShadow,
            fontSize: style.fontSize,
            fontWeight: style.fontWeight,
            colors: Object.fromEntries(
              colorProperties.map((property) => [property, style.getPropertyValue(property)]),
            ),
          };
        }),
    { radiusProperties: RADIUS_PROPERTIES, colorProperties: COLOR_PROPERTIES, signal: SIGNAL },
  );
}

/** How far a computed colour is from grey: oklch chroma, or the spread of an rgb colour. */
function chromaOf(color: string): number | null {
  const rgb = /^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/u.exec(color);
  if (rgb !== null) {
    if (rgb[4] === "0") {
      return 0;
    }
    const channels = [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])];
    return (Math.max(...channels) - Math.min(...channels)) / 255;
  }
  const oklch = /^oklch\([\d.]+ ([\d.]+)/u.exec(color);
  return oklch === null ? null : Number(oklch[1]);
}

function findingsOf(measured: Measured): Finding[] {
  const found: Finding[] = [];
  const report = (problem: string): void => {
    found.push({ element: measured.element, problem });
  };
  for (const [property, radius] of Object.entries(measured.radii)) {
    if (radius !== "0px") {
      report(`${property} ${radius}`);
    }
  }
  if (measured.boxShadow !== "none") {
    report(`box-shadow ${measured.boxShadow}`);
  }
  if (!measured.hidden && !SIZES_PX.has(measured.fontSize)) {
    report(`font-size ${measured.fontSize}`);
  }
  if (!measured.hidden && !WEIGHTS.has(measured.fontWeight)) {
    report(`font-weight ${measured.fontWeight}`);
  }
  if (!measured.signal) {
    for (const [property, value] of Object.entries(measured.colors)) {
      const chroma = chromaOf(value);
      if (chroma === null || chroma > CHROMA_MAX) {
        report(`${property} ${value}`);
      }
    }
  }
  return found;
}

/** Every element under `<body>` that breaks a law of the design, as it renders in the browser. */
async function lawBreaks(page: Page): Promise<Finding[]> {
  return (await measureBody(page)).flatMap((measured) => findingsOf(measured));
}

async function ownerPage(page: Page, world: World): Promise<void> {
  addJoinRequest(world, "dave");
  addJoinRequest(world, "mallory", "wrong-key");
  const owner = seedOwner(world);
  await openCache(page, world);
  await unlock(page, owner.passphrase);
  await expect(page.getByRole("button", { name: "Add to the roster" })).toBeEnabled();
}

const PAGES: readonly (readonly [string, (page: Page, world: World) => Promise<void>])[] = [
  [
    "sign-in",
    async (page, world) => {
      await page.goto(`${world.origin}/app/?tenant=t_2h8k4m6p9q1r3s5t7v0w2x4y6z`);
      await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
    },
  ],
  [
    "caches",
    async (page, world) => {
      await signIn(page, world);
      await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
    },
  ],
  ["cache, owner key unlocked", ownerPage],
  [
    "sign-in settings",
    async (page, world) => {
      await openSignInSettings(page, world);
      await expect(page.getByRole("button", { name: "Clear the sign-in issuer" })).toBeVisible();
    },
  ],
];

for (const scheme of ["light", "dark"] as const) {
  for (const [name, open] of PAGES) {
    test(`the ${name} page keeps the laws of the design in the ${scheme} theme`, async ({
      page,
      world,
    }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await open(page, world);
      expect(await lawBreaks(page)).toEqual([]);
    });
  }
}

interface PlatformFont {
  readonly familyName: string;
  readonly isCustomFont: boolean;
}

/** The fonts the browser actually painted a node with, not the ones the stylesheet asked for. */
async function paintedFonts(page: Page, selector: string): Promise<PlatformFont[]> {
  const session = await page.context().newCDPSession(page);
  try {
    await session.send("DOM.enable");
    await session.send("CSS.enable");
    const { root } = await session.send("DOM.getDocument", { depth: 0 });
    const { nodeId } = await session.send("DOM.querySelector", {
      nodeId: root.nodeId,
      selector,
    });
    expect(nodeId, `${selector} is in the page`).toBeGreaterThan(0);
    const { fonts } = await session.send("CSS.getPlatformFontsForNode", { nodeId });
    return fonts;
  } finally {
    await session.detach();
  }
}

const PROBES = {
  prose: "main p, main dd, main td",
  code: "main code, main pre",
  chrome: "nav [data-theme-control] button, main th, main dt, main .badge, main .button",
};

async function familiesOf(page: Page, selector: string): Promise<string[]> {
  return page.evaluate(
    (probe) =>
      [...document.querySelectorAll(probe)].map((node) => getComputedStyle(node).fontFamily),
    selector,
  );
}

const FACES: readonly (readonly [string, string, RegExp])[] = [
  ["the wordmark", "nav .font-wordmark", /Michroma/u],
  ["a chrome label", "nav [data-theme-control] button", /Martian Mono/u],
  ["body text", "#facts-body dd:not(:has(code))", /IBM Plex Sans/u],
  ["a code element", "[data-testid=cache-toml] code", /IBM Plex Mono/u],
];

test("the built pages paint the wordmark, chrome, prose and code in the four faces", async ({
  page,
  world,
}) => {
  await openCache(page, world);
  await expect(page.getByTestId("cache-toml")).toBeVisible();
  await page.evaluate(async () => document.fonts.ready);

  const painted = await Promise.all(
    FACES.map(async ([, selector]) => paintedFonts(page, selector)),
  );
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

test("Martian Mono stays out of prose and code, and Plex Mono out of chrome", async ({
  page,
  world,
}) => {
  await openCache(page, world);
  await expect(page.getByTestId("cache-toml")).toBeVisible();

  const prose = await familiesOf(page, PROBES.prose);
  const code = await familiesOf(page, PROBES.code);
  const chrome = await familiesOf(page, PROBES.chrome);
  expect(prose.length).toBeGreaterThan(0);
  expect(code.length).toBeGreaterThan(0);
  expect(chrome.length).toBeGreaterThan(0);
  for (const family of [...prose, ...code]) {
    expect(family).not.toContain("Martian Mono");
  }
  for (const family of chrome) {
    expect(family).toContain("Martian Mono");
  }
});
