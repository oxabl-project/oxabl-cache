import { expect, test } from "./support/fixtures.ts";
import { CACHE_MAIN } from "./support/data.ts";
import { sessionStorageText } from "./support/flows.ts";
import { openCache, seedOwner, unlock } from "./support/owner-flows.ts";
import { otherCacheOwner } from "./support/owner-world.ts";

const OWNER_PANEL = "#owner-vault-body";

test("without a vault the panel tells the owner to make one, and offers no passphrase field", async ({
  page,
  world,
}) => {
  world.api.state.cacheAdmin = true;
  await openCache(page, world);

  const panel = page.locator(OWNER_PANEL);
  await expect(panel).toContainText("has no owner vault for this cache");
  await expect(page.getByTestId("vault-command")).toHaveText("oxabl-cache owner vault");
  await expect(panel).toContainText("password manager");
  await expect(page.getByLabel("Vault passphrase")).toHaveCount(0);
  await panel.getByRole("button", { name: "Copy command" }).click();
  await expect(panel.getByText("Copied.")).toBeVisible();
  expect(await page.evaluate(async () => navigator.clipboard.readText())).toBe(
    "oxabl-cache owner vault",
  );
  await expect(page.locator("#join-requests-body")).not.toContainText("Add to the roster");
});

test("without cache:admin the owner key panel says it needs an owner", async ({ page, world }) => {
  await openCache(page, world);

  const panel = page.locator(OWNER_PANEL);
  await expect(panel).toContainText("This needs a cache owner");
  await expect(panel.locator("[data-state=needs-admin]")).toBeVisible();
  await expect(page.getByLabel("Vault passphrase")).toHaveCount(0);
});

test("a wrong passphrase unlocks nothing and keeps nothing", async ({ page, world }) => {
  seedOwner(world);
  await openCache(page, world);
  await expect(page.locator(OWNER_PANEL).locator("[data-state=locked]")).toBeVisible();

  await unlock(page, "wrong-wrong-wrong-wrong-wrong-wrong");

  await expect(page.locator("#owner-vault-message")).toContainText("The vault did not open");
  await expect(page.locator(OWNER_PANEL).locator("[data-state=locked]")).toBeVisible();
  await expect(page.locator(OWNER_PANEL).locator("[data-state=unlocked]")).toHaveCount(0);
  await expect(page.getByLabel("Vault passphrase")).toHaveValue("");
  await expect(page.getByTestId("approve-command")).toBeVisible();
  await expect(page.getByRole("button", { name: "Add to the roster" })).toHaveCount(0);
  const stored = await sessionStorageText(page);
  expect(stored).not.toContain("wrong-wrong");
});

test("unlocking shows the owner's key and the trust note, and clears the passphrase", async ({
  page,
  world,
}) => {
  const owner = seedOwner(world);
  await openCache(page, world);

  await unlock(page, owner.passphrase);

  const panel = page.locator(OWNER_PANEL);
  await expect(panel.locator("[data-state=unlocked]")).toBeVisible();
  await expect(page.getByTestId("owner-signing-key")).toHaveText(owner.signingKey);
  await expect(panel).toContainText("This vault belongs to this cache.");
  await expect(panel).toContainText("until you lock it or close the tab");
  await expect(page.getByLabel("Vault passphrase")).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText(owner.passphrase);
  const stored = await sessionStorageText(page);
  expect(stored).not.toContain(owner.passphrase);
});

test("a vault for another cache is refused", async ({ page, world }) => {
  seedOwner(world);
  const other = otherCacheOwner();
  world.api.state.vault = { version: 1, bytes: Buffer.from(other.vault) };
  await openCache(page, world);

  await unlock(page, other.passphrase);

  await expect(page.locator("#owner-vault-message")).toContainText("belongs to another cache");
  await expect(page.locator(OWNER_PANEL).locator("[data-state=unlocked]")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Add to the roster" })).toHaveCount(0);
  expect(
    world.api.requests.filter((r) => r.method !== "GET" && r.url.includes(CACHE_MAIN)),
  ).toEqual([]);
});

test("lock takes approving away and shows the locked state again", async ({ page, world }) => {
  const owner = seedOwner(world);
  await openCache(page, world);
  await unlock(page, owner.passphrase);
  await expect(page.locator("#join-requests-body")).not.toContainText("Loading");
  await expect(page.getByTestId("approve-command")).toHaveCount(0);

  await page.getByRole("button", { name: "Lock", exact: true }).click();

  await expect(page.locator(OWNER_PANEL).locator("[data-state=locked]")).toBeVisible();
  await expect(page.getByRole("button", { name: "Lock", exact: true })).toHaveCount(0);
  await expect(page.getByTestId("approve-command")).toBeVisible();
  await expect(page.getByRole("button", { name: "Add to the roster" })).toHaveCount(0);
  await expect(page.getByLabel("Vault passphrase")).toBeVisible();
});
