import type { Page, Response } from "@playwright/test";
import { expect, test } from "./support/fixtures.ts";
import { openSignInSettings, panel, signIn } from "./support/flows.ts";
import { CACHE_MAIN } from "./support/data.ts";
import type { World } from "./support/site.ts";

const VALUE = "/oxabl-readers-4f1c";

async function fillPolicy(page: Page, world: World, name: string, value: string): Promise<void> {
  await page.getByLabel("Name", { exact: true }).fill(name);
  await page.getByLabel("Issuer", { exact: true }).selectOption(world.idp.issuer);
  await page.getByLabel("Value").fill(value);
}

function policyCalls(world: World): { method: string; body: string }[] {
  return world.api.requests.filter((request) => request.url === "/v1/tenant/access-policies");
}

function policyPosts(world: World): number {
  return policyCalls(world).filter((call) => call.method === "POST").length;
}

test("the caches page links to sign-in settings only for a tenant admin", async ({
  page,
  world,
}) => {
  await signIn(page, world);
  await expect(page.getByRole("link", { name: "Sign-in settings" })).toBeVisible();

  world.api.state.tenantAdmin = false;
  await page.reload();
  await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Sign-in settings" })).toHaveCount(0);
});

test("the sign-in issuer is shown, cleared and set from the registered issuers", async ({
  page,
  world,
}) => {
  await openSignInSettings(page, world);
  const issuer = panel(page, "Sign-in issuer");
  await expect(issuer).toContainText(world.idp.issuer);
  await expect(issuer).toContainText("oxabl-cache:t_2h8k4m6p9q1r3s5t7v0w2x4y6z");

  await issuer.getByRole("button", { name: "Clear the sign-in issuer" }).click();
  await expect(issuer.locator("[data-state=no-sign-in]")).toBeVisible();
  await expect(issuer).toContainText("The sign-in issuer is cleared.");
  expect(
    world.api.requests.some((r) => r.method === "DELETE" && r.url === "/v1/tenant/sign-in"),
  ).toBe(true);

  await issuer.getByLabel("Registered issuers").selectOption(world.idp.issuer);
  await issuer.getByRole("button", { name: "Use as sign-in issuer" }).click();
  await expect(issuer).toContainText("The sign-in issuer is set.");
  await expect(issuer).toContainText(`Sign-in issuer${world.idp.issuer}`);
  const put = world.api.requests.find((r) => r.method === "PUT" && r.url === "/v1/tenant/sign-in");
  expect(JSON.parse(put?.body ?? "{}")).toEqual({ issuer: world.idp.issuer });
});

test("a tenant with no sign-in issuer sees how to set one", async ({ page, world }) => {
  await openSignInSettings(page, world);
  world.api.state.loginConfig = null;
  await page.reload();

  await expect(panel(page, "Sign-in issuer").locator("[data-state=no-sign-in]")).toBeVisible();
  await expect(panel(page, "Sign-in issuer").getByRole("alert")).toHaveCount(0);
});

test("a policy is created with its grants, listed without its value, and the form is cleared", async ({
  page,
  world,
}) => {
  await openSignInSettings(page, world);
  const policies = panel(page, "Access policies");
  await expect(policies).toContainText("people whose identity provider token holds this value");
  await expect(policies).toContainText("never returns a policy's value");

  await fillPolicy(page, world, "readers", VALUE);
  await page.getByLabel("read on Monorepo main").check();
  await page.getByLabel("also write:personal on Monorepo main").check();
  const responses: Promise<string>[] = [];
  page.on("response", (response: Response) => {
    if (response.url().includes("/v1/tenant/access-policies")) {
      responses.push(response.text());
    }
  });
  await policies.getByRole("button", { name: "Add policy" }).click();

  await expect(policies).toContainText("The policy readers is saved");
  const row = policies.getByRole("row", { name: /readers/u });
  await expect(row).toContainText(world.idp.issuer);
  await expect(row).toContainText("groups");
  await expect(row).toContainText("read, write:personal on Monorepo main");
  const created = policyCalls(world).find((call) => call.method === "POST");
  expect(JSON.parse(created?.body ?? "{}")).toEqual({
    name: "readers",
    issuer: world.idp.issuer,
    claim: "groups",
    value: VALUE,
    grants: [{ cache: CACHE_MAIN, scopes: ["read", "write:personal"] }],
  });

  await expect(page.getByLabel("Value")).toHaveValue("");
  await expect(page.getByLabel("Name", { exact: true })).toHaveValue("");
  await expect(page.locator("body")).not.toContainText(VALUE);
  await expect.poll(() => responses.length).toBeGreaterThanOrEqual(2);
  for (const body of await Promise.all(responses)) {
    expect(body, "no answer of the policy routes carries the value").not.toContain(VALUE);
  }
});

test("a policy is deleted by name alone", async ({ page, world }) => {
  world.api.state.accessPolicies.push({
    name: "readers",
    issuer: world.idp.issuer,
    claim: "groups",
    value: VALUE,
    grants: [{ cache: CACHE_MAIN, scopes: ["read"] }],
    createdAt: 1_790_000_000,
  });
  await openSignInSettings(page, world);
  const policies = panel(page, "Access policies");
  await expect(policies.getByRole("row", { name: /readers/u })).toBeVisible();

  await policies.getByRole("button", { name: "Delete policy readers" }).click();

  await expect(policies).toContainText("The policy readers is deleted.");
  await expect(policies.getByRole("row", { name: /readers/u })).toHaveCount(0);
  const call = policyCalls(world).find((entry) => entry.method === "DELETE");
  expect(
    JSON.parse(call?.body ?? "{}"),
    "the request names the policy and carries nothing else",
  ).toEqual({
    name: "readers",
  });
  expect(world.api.state.accessPolicies).toEqual([]);
});

test("the server's refusal is shown next to the form: 409, 400 and 501", async ({
  page,
  world,
}) => {
  world.api.state.accessPolicies.push({
    name: "readers",
    issuer: world.idp.issuer,
    claim: "groups",
    value: "/other",
    grants: [{ cache: CACHE_MAIN, scopes: ["read"] }],
    createdAt: 1_790_000_000,
  });
  await openSignInSettings(page, world);
  const policies = panel(page, "Access policies");
  await page.getByLabel("read on Monorepo main").check();

  await fillPolicy(page, world, "readers", VALUE);
  await policies.getByRole("button", { name: "Add policy" }).click();
  await expect(policies.getByRole("alert")).toContainText("409");
  await expect(policies.getByRole("alert")).toContainText(
    "a policy of this name exists with other content",
  );
  await expect(page.getByLabel("Value")).toHaveValue(VALUE);

  world.api.state.issuers.splice(world.api.state.issuers.indexOf(world.idp.issuer), 1);
  await fillPolicy(page, world, "new-readers", VALUE);
  await policies.getByRole("button", { name: "Add policy" }).click();
  await expect(policies.getByRole("alert")).toContainText("400");
  await expect(policies.getByRole("alert")).toContainText("the issuer is not registered");

  world.api.state.issuers.push(world.idp.issuer);
  world.api.state.policiesConfigured = false;
  await policies.getByRole("button", { name: "Add policy" }).click();
  await expect(policies.getByRole("alert")).toContainText("501");
  await expect(policies.getByRole("alert")).toContainText("claim hash key");
});

test("the form refuses what the server would, without a request", async ({ page, world }) => {
  await openSignInSettings(page, world);
  const policies = panel(page, "Access policies");

  await policies.getByRole("button", { name: "Add policy" }).click();
  await expect(policies.getByRole("alert")).toContainText(
    "The name is 1 to 128 printable characters.",
  );
  await expect(policies.getByRole("alert")).toContainText("The value is 1 to 512 bytes.");
  await expect(policies.getByRole("alert")).toContainText("Grant read on at least one cache.");

  await fillPolicy(page, world, "n".repeat(129), "é".repeat(257));
  await page.getByLabel("read on Monorepo main").check();
  await policies.getByRole("button", { name: "Add policy" }).click();
  await expect(policies.getByRole("alert")).toContainText("128 printable");
  await expect(policies.getByRole("alert")).toContainText("512 bytes");
  expect(policyPosts(world), "no POST was sent").toBe(0);

  await page.getByLabel("Claim").fill("has space");
  await policies.getByRole("button", { name: "Add policy" }).click();
  await expect(policies.getByRole("alert")).toContainText("printable ASCII");
});

test("without tenant admin both panels say so and offer no form", async ({ page, world }) => {
  await signIn(page, world);
  world.api.state.tenantAdmin = false;
  await page.goto(`${world.origin}/app/sign-in/`);

  await Promise.all(
    ["Sign-in issuer", "Access policies"].map(async (name) => {
      const section = panel(page, name);
      await expect(section).toContainText("This needs a tenant admin");
      await expect(section.getByRole("alert")).toHaveCount(0);
    }),
  );
  await expect(page.getByRole("button", { name: "Add policy" })).toHaveCount(0);
});
