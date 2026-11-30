import { expect, test } from "./support/fixtures.ts";
import { signIn } from "./support/flows.ts";
import { CACHE_MAIN } from "./support/data.ts";
import type { World } from "./support/site.ts";

const DESCRIPTOR_HEAD = "oxabl-cache-member-1";
const ID_TOKEN = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJ1c2VyLTIifQ.c2lnbmF0dXJl";

function addRequests(world: World, labels: readonly string[]): string[] {
  const descriptors = labels.map(
    (label, index) => `${DESCRIPTOR_HEAD}${String(index)}${"q".repeat(120)}${label}END`,
  );
  for (const [index, label] of labels.entries()) {
    world.api.state.joinRequests.push({
      id: `j_${String(index).padStart(26, "0")}`,
      label,
      descriptor: descriptors[index] ?? "",
      idToken: ID_TOKEN,
      createdAt: Math.floor(Date.now() / 1000) - 3_600 * (index + 1),
    });
  }
  return descriptors;
}

test("an owner sees pending requests, the approve command and a badge", async ({ page, world }) => {
  world.api.state.cacheAdmin = true;
  const [first] = addRequests(world, ["ada", "grace"]);
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  const panel = page.locator("#join-requests-body");
  await expect(panel.getByRole("row", { name: /ada/u })).toContainText("1 hour ago");
  await expect(panel.getByRole("row", { name: /grace/u })).toContainText("2 hours ago");
  await expect(page.locator("#join-requests-badge")).toHaveText("2 pending");
  const descriptor = panel.getByRole("row", { name: /ada/u }).locator("code");
  await expect(descriptor).toContainText("…");
  expect(await descriptor.innerText()).not.toBe(first);
  await expect(descriptor).toHaveAttribute("title", first ?? "");

  await expect(page.getByTestId("approve-command")).toHaveText(
    "oxabl-cache approve --admit groups=<group>",
  );
  await expect(panel).toContainText("checks each sign-in itself");
  await expect(panel.getByRole("button", { name: /approve/iu })).toHaveCount(0);
  await panel.getByRole("button", { name: "Copy command" }).click();
  await expect(panel.getByText("Copied.")).toBeVisible();
  expect(await page.evaluate(async () => navigator.clipboard.readText())).toBe(
    "oxabl-cache approve --admit groups=<group>",
  );
});

test("the page never holds the ID token the server sends with a request", async ({
  page,
  world,
}) => {
  world.api.state.cacheAdmin = true;
  addRequests(world, ["ada"]);
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();
  await expect(page.locator("#join-requests-body")).toContainText("ada");

  await expect(page.locator("body")).not.toContainText(ID_TOKEN);
  const stored = await page.evaluate(() => {
    const entries: string[] = [];
    for (let index = 0; index < window.sessionStorage.length; index += 1) {
      const key = window.sessionStorage.key(index) ?? "";
      entries.push(`${key}=${window.sessionStorage.getItem(key) ?? ""}`);
    }
    return entries.join("\n");
  });
  expect(stored).not.toContain(ID_TOKEN);
  const html = await page.content();
  expect(html).not.toContain(ID_TOKEN);
});

test("no pending request shows an empty state and no badge", async ({ page, world }) => {
  world.api.state.cacheAdmin = true;
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  await expect(page.locator("#join-requests-body")).toContainText("No join request is waiting.");
  await expect(page.locator("#join-requests-badge")).toBeHidden();
});

test("without cache:admin the panel says it needs an owner, not a tenant admin", async ({
  page,
  world,
}) => {
  addRequests(world, ["ada"]);
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  const panel = page.locator("#join-requests-body");
  await expect(panel).toContainText("This needs a cache owner");
  await expect(panel.locator("[data-state=needs-admin]")).toBeVisible();
  await expect(panel.getByRole("alert")).toHaveCount(0);
  await expect(page.locator("#join-requests-badge")).toBeHidden();
  await expect(panel).not.toContainText("ada");
});

test("the caches list badges owned caches with pending requests", async ({ page, world }) => {
  world.api.state.cacheAdmin = true;
  addRequests(world, ["ada", "grace", "linus"]);
  await signIn(page, world);

  const main = page.getByRole("row", { name: /Monorepo main/u });
  await expect(main.getByTestId("pending-badge")).toHaveText("3 pending");
  await expect(
    page.getByRole("row", { name: /Docs site/u }).getByTestId("pending-badge"),
  ).toHaveCount(0);
  const counted = world.api.requests.filter((request) => request.url.endsWith("/join-requests"));
  expect(
    counted.map((request) => request.url),
    "only the cache where the person holds cache:admin is counted",
  ).toEqual([`/v1/caches/${CACHE_MAIN}/join-requests`]);
});

test("a failed count leaves the list whole, with no badge", async ({ page, world }) => {
  world.api.state.cacheAdmin = true;
  addRequests(world, ["ada"]);
  world.api.state.failing.set(`/v1/caches/${CACHE_MAIN}/join-requests`, 500);
  await signIn(page, world);

  await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Docs site" })).toBeVisible();
  await expect(page.getByTestId("pending-badge")).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect
    .poll(() => world.api.requests.filter((r) => r.url.endsWith("/join-requests")).length)
    .toBe(1);
});

test("a cache with nothing pending shows no badge in the list", async ({ page, world }) => {
  world.api.state.cacheAdmin = true;
  await signIn(page, world);

  await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
  await expect
    .poll(() => world.api.requests.filter((r) => r.url.endsWith("/join-requests")).length)
    .toBe(1);
  await expect(page.getByTestId("pending-badge")).toHaveCount(0);
});
