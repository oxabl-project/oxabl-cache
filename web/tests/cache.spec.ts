import { expect, test } from "./support/fixtures.ts";
import { panel, signIn } from "./support/flows.ts";
import {
  CACHE_MAIN,
  OWNER_KEY_HEX,
  ownerKeyText,
  PRINCIPAL,
  SECOND_OWNER_KEY_HEX,
  TENANT,
} from "./support/data.ts";

test("the caches page lists what the caller can see, with the admin's extra columns", async ({
  page,
  world,
}) => {
  await signIn(page, world);

  const row = page.getByRole("row", { name: /Monorepo main/u });
  await expect(row).toContainText(CACHE_MAIN);
  await expect(row).toContainText("read, write:personal");
  await expect(row).toContainText("v12");
  await expect(row).toContainText("30 days");
  await expect(page.getByRole("row", { name: /Docs site/u })).toBeVisible();
});

test("the cache page shows its ids, quota and a cache.toml that matches the API", async ({
  page,
  world,
}) => {
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  await expect(page.getByRole("heading", { name: "Monorepo main", level: 1 })).toBeVisible();
  const connection = panel(page, "Connection");
  await expect(connection).toContainText(world.origin);
  await expect(connection).toContainText(TENANT);
  await expect(connection).toContainText(CACHE_MAIN);
  await expect(connection).toContainText("Epoch3");
  await expect(connection).toContainText("Roster version12");
  await expect(connection).toContainText(PRINCIPAL);
  await expect(panel(page, "Quota and usage")).toContainText("20.0 GiB");

  const expected = [
    `server = "${world.origin}"`,
    `tenant = "${TENANT}"`,
    `cache = "${CACHE_MAIN}"`,
    `owner_keys = ["${ownerKeyText(OWNER_KEY_HEX)}", "${ownerKeyText(SECOND_OWNER_KEY_HEX)}"]`,
    "min_roster_version = 12",
    "",
    "[login]",
    `issuer = "${world.idp.issuer}"`,
    `client_id = "oxabl-cache:${TENANT}"`,
    "",
  ].join("\n");
  await expect(page.getByTestId("cache-toml")).toHaveText(expected);

  await page.getByRole("button", { name: "Copy cache.toml" }).click();
  await expect(page.getByText("Copied.")).toBeVisible();
  expect(await page.evaluate(async () => navigator.clipboard.readText())).toBe(expected);
});

test("the cache page lists keys, tokens with expiry, users, grants, issuers and policies", async ({
  page,
  world,
}) => {
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  const keys = panel(page, "Owner public keys");
  await expect(keys).toContainText(ownerKeyText(OWNER_KEY_HEX));
  await expect(keys).toContainText(ownerKeyText(SECOND_OWNER_KEY_HEX));

  const tokens = panel(page, "Tokens");
  await expect(tokens.getByRole("row", { name: /ci-main/u })).toContainText("in 5 days");
  await expect(tokens.getByRole("row", { name: /ci-old/u })).toContainText("expired");
  await expect(tokens).not.toContainText("other-cache-token");

  await expect(panel(page, "Users")).toContainText("ada");
  await expect(panel(page, "Users")).toContainText("read, cache:admin");
  await expect(panel(page, "Grants")).toContainText("this cache");
  await expect(panel(page, "OIDC issuers")).toContainText("github");
  await expect(panel(page, "OIDC policies")).toContainText("main-branch");
});

test("without tenant admin, the admin panels say so and the rest still shows", async ({
  page,
  world,
}) => {
  world.api.state.tenantAdmin = false;
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  await expect(panel(page, "Connection")).toContainText(CACHE_MAIN);
  const names = [
    "Repository file: .oxabl/cache.toml",
    "Owner public keys",
    "Tokens",
    "Users",
    "Grants",
    "OIDC issuers",
    "OIDC policies",
  ];
  await Promise.all(
    names.map(async (name) => {
      const section = panel(page, name);
      await expect(section).toContainText("This needs a tenant admin");
      await expect(section.locator("[data-state=needs-admin]")).toBeVisible();
      await expect(section.getByRole("alert")).toHaveCount(0);
    }),
  );
  await expect(page.getByTestId("cache-toml")).toHaveCount(0);
});

test("a panel that fails for another reason shows an error, not the admin notice", async ({
  page,
  world,
}) => {
  world.api.state.failing.set("/v1/tenant/tokens", 500);
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  const tokens = panel(page, "Tokens");
  await expect(tokens.getByRole("alert")).toContainText("500");
  await expect(tokens).not.toContainText("needs a tenant admin");
  await expect(panel(page, "Users")).toContainText("ada");
});

test("a cache the server does not know shows a problem, not a broken page", async ({
  page,
  world,
}) => {
  await signIn(page, world);
  await page.goto(`${world.origin}/app/cache/?id=c_1b4c6d8e0f2g3h5j7k9m1n3p5q`);

  await expect(page.getByRole("alert")).toContainText("does not have this");
});

test("an address that is not a cache id never reaches the server", async ({ page, world }) => {
  await signIn(page, world);
  const before = world.api.requests.length;
  await page.goto(`${world.origin}/app/cache/?id=../../v1/me`);

  await expect(page.getByRole("alert")).toContainText("names no cache");
  expect(world.api.requests.slice(before).filter((r) => r.url.includes("/v1/caches"))).toEqual([]);
});

test("cache.toml has no [login] table when the server offers no sign-in", async ({
  page,
  world,
}) => {
  await signIn(page, world);
  world.api.state.loginConfig = null;
  await page.getByRole("link", { name: "Monorepo main" }).click();

  const file = page.getByTestId("cache-toml");
  await expect(file).toContainText("min_roster_version = 12");
  await expect(file).not.toContainText("[login]");
});

test("on a single-tenant server the cache page asks for the login configuration without a tenant", async ({
  page,
  world,
}) => {
  world.api.state.singleTenant = true;
  await signIn(page, world, false);
  await page.getByRole("link", { name: "Monorepo main" }).click();

  await expect(page.getByTestId("cache-toml")).toContainText("[login]");
  const asked = world.api.requests.filter((request) =>
    request.url.startsWith("/v1/auth/login-config"),
  );
  expect(asked.map((request) => request.url)).toEqual([
    "/v1/auth/login-config",
    "/v1/auth/login-config",
  ]);
});
