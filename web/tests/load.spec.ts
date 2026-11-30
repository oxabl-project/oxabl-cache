import type { Page } from "@playwright/test";
import { expect, test } from "./support/fixtures.ts";
import { homeUrl, signIn } from "./support/flows.ts";
import {
  cumulative,
  describeShifts,
  readShifts,
  recordShifts,
  slowNetwork,
} from "./support/load.ts";
import { addJoinRequest, seedOwner } from "./support/owner-flows.ts";
import { CACHE_MAIN } from "./support/data.ts";
import type { World } from "./support/site.ts";

/**
 * A page that scores more than this on a first load is moving under the reader's eyes. Browsers
 * call 0.1 good. The pages score 0 now, and a late line of text above a list scored 0.003, so the
 * bound sits below that.
 */
const SHIFT_SCORE_MAX = 0.001;

const VIEWPORTS = [
  { name: "1280px", width: 1280, height: 800 },
  { name: "390px", width: 390, height: 844 },
] as const;

interface Scenario {
  readonly name: string;
  /** Sets the world and the tab up, on a fast network, and returns the address to load slowly. */
  readonly prepare: (page: Page, world: World) => Promise<string> | string;
}

/** Text a page shows only while it waits for the server, and no longer once it is done. */
const WAITING = /Loading…|Checking how this server signs people in|Finishing the sign-in/u;

async function signedIn(page: Page, world: World, path: string): Promise<string> {
  await signIn(page, world);
  return `${world.origin}/app/${path}`;
}

async function ownerWithRequests(page: Page, world: World): Promise<string> {
  addJoinRequest(world, "dave");
  addJoinRequest(world, "mallory", "wrong-key");
  seedOwner(world);
  return signedIn(page, world, `cache/?id=${CACHE_MAIN}`);
}

const SCENARIOS: readonly Scenario[] = [
  {
    name: "home",
    prepare: (_page, world) => homeUrl(world),
  },
  {
    name: "home, sent back after the session ended",
    prepare: (_page, world) => `${homeUrl(world)}&reason=expired`,
  },
  {
    name: "caches, for a tenant admin who owns one",
    prepare: async (page, world) => {
      addJoinRequest(world, "dave");
      seedOwner(world);
      return signedIn(page, world, "caches/");
    },
  },
  {
    name: "caches, for a member",
    prepare: async (page, world) => {
      world.api.state.tenantAdmin = false;
      return signedIn(page, world, "caches/");
    },
  },
  { name: "cache, for an owner", prepare: ownerWithRequests },
  {
    name: "cache, for a member",
    prepare: async (page, world) => {
      world.api.state.tenantAdmin = false;
      return signedIn(page, world, `cache/?id=${CACHE_MAIN}`);
    },
  },
  {
    name: "sign-in settings",
    prepare: async (page, world) => signedIn(page, world, "sign-in/"),
  },
  {
    name: "callback that fails",
    prepare: (_page, world) => `${world.origin}/app/callback/?code=x&state=y`,
  },
];

for (const viewport of VIEWPORTS) {
  for (const scenario of SCENARIOS) {
    test(`the ${scenario.name} page does not move while it loads at ${viewport.name}`, async ({
      page,
      world,
    }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      await recordShifts(page);
      const address = await scenario.prepare(page, world);
      await slowNetwork(page);
      await page.goto(address);
      await expect(page.locator("main").getByText(WAITING).filter({ visible: true })).toHaveCount(
        0,
      );

      const shifts = await readShifts(page);
      test.info().annotations.push({
        type: "layout-shift",
        description: `${cumulative(shifts).toFixed(4)} ${describeShifts(shifts)}`,
      });
      expect(
        cumulative(shifts),
        `layout shift on first load: ${describeShifts(shifts)}`,
      ).toBeLessThanOrEqual(SHIFT_SCORE_MAX);
    });
  }
}
