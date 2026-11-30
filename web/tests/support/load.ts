import type { Page } from "@playwright/test";

/**
 * Network the way a person on a normal connection meets it: every API call and every font takes a
 * little while, and not the same while. The fake server answers at once, so the delay is made here.
 */
const API_DELAYS_MS: readonly (readonly [RegExp, number])[] = [
  [/\/v1\/auth\/login-config/u, 150],
  [/\/v1\/me$/u, 150],
  [/\/v1\/caches\/c_[0-9a-z]+$/u, 190],
  [/\/join-requests/u, 230],
  [/\/vault$/u, 120],
  [/\/owner-keys$/u, 170],
  [/\/v1\/tenant\/tokens/u, 210],
  [/\/v1\/tenant\/users/u, 130],
  [/\/v1\/tenant\/grants/u, 180],
  [/\/v1\/tenant\/oidc\/issuers/u, 140],
  [/\/v1\/tenant\/oidc\/policies/u, 200],
  [/\/v1\/tenant\/caches$/u, 160],
];
const API_DELAY_DEFAULT_MS = 150;
const FONT_DELAY_MS = 120;
/** The page scripts arrive after the first paint: the frame a person sees first is the static one. */
const SCRIPT_DELAY_MS = 80;

/** Time to let a page finish moving after its last visible change. */
export const QUIET_MS = 400;

async function sleep(milliseconds: number): Promise<void> {
  await new Promise<void>((resolve) => {
    setTimeout(resolve, milliseconds);
  });
}

/** Delays every call to `/v1/`, every font file and every page script, from now on. */
export async function slowNetwork(page: Page): Promise<void> {
  await page.route(/\/v1\//u, async (route) => {
    const { pathname } = new URL(route.request().url());
    const delay = API_DELAYS_MS.find(([pattern]) => pattern.test(pathname))?.[1];
    await sleep(delay ?? API_DELAY_DEFAULT_MS);
    await route.fallback();
  });
  await page.route(/\.woff2$/u, async (route) => {
    await sleep(FONT_DELAY_MS);
    await route.fallback();
  });
  await page.route(/\/_astro\/[^/]+\.js$/u, async (route) => {
    await sleep(SCRIPT_DELAY_MS);
    await route.fallback();
  });
}

/**
 * Records every layout shift of each document the page loads, from the first frame, the way a
 * browser scores them: a shift within half a second of a person's input does not count.
 */
const RECORD_SHIFTS = `
const shifts = [];
const sourcesOf = (entry) =>
  entry.sources.map((source) => {
    const node = source.node;
    return node === null || node === undefined
      ? "(gone)"
      : node.nodeName.toLowerCase() + (node.id ? "#" + node.id : "");
  });
const keep = (entries) => {
  for (const entry of entries) {
    if (!entry.hadRecentInput) {
      shifts.push({ value: entry.value, sources: sourcesOf(entry) });
    }
  }
};
const observer = new PerformanceObserver((list) => keep(list.getEntries()));
observer.observe({ type: "layout-shift", buffered: true });
Object.defineProperty(window, "oxablReadShifts", {
  value: () => {
    keep(observer.takeRecords());
    return shifts;
  },
});
`;

export interface Shift {
  readonly value: number;
  readonly sources: readonly string[];
}

/** Starts recording on every document the page opens from now on. */
export async function recordShifts(page: Page): Promise<void> {
  await page.addInitScript(RECORD_SHIFTS);
}

function isShift(value: unknown): value is Shift {
  return (
    typeof value === "object" &&
    value !== null &&
    "value" in value &&
    typeof value.value === "number" &&
    "sources" in value &&
    Array.isArray(value.sources)
  );
}

/** The shifts of the document now showing, after the browser has had time to report them. */
export async function readShifts(page: Page): Promise<Shift[]> {
  await page.evaluate(
    async () =>
      new Promise<void>((resolve) => {
        requestAnimationFrame(() => {
          requestAnimationFrame(() => {
            resolve();
          });
        });
      }),
  );
  await sleep(QUIET_MS);
  const read: unknown = await page.evaluate("window.oxablReadShifts()");
  return Array.isArray(read) ? read.filter((entry) => isShift(entry)) : [];
}

/** The page's cumulative layout shift: the sum of its shifts. */
export function cumulative(shifts: readonly Shift[]): number {
  return shifts.reduce((total, shift) => total + shift.value, 0);
}

/** Says what moved, for a failure message. */
export function describeShifts(shifts: readonly Shift[]): string {
  return shifts.map((shift) => `${shift.value.toFixed(4)} ${shift.sources.join(", ")}`).join("; ");
}
