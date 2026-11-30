import type { Page } from "@playwright/test";
import { expect, test } from "./support/fixtures.ts";
import {
  addJoinRequest,
  cacheChanges,
  openCache,
  rosterPath,
  seedOwner,
  statePath,
  unlock,
  vaultPath,
} from "./support/owner-flows.ts";
import {
  describeRoster,
  highWaterOf,
  strangerRoster,
  type TestOwner,
} from "./support/owner-world.ts";
import type { World } from "./support/site.ts";

const JOIN_PANEL = "#join-requests-body";
const ADD = "Add to the roster";

function requestTo(world: World, method: string, url: string): Buffer[] {
  return world.api.requests
    .filter((request) => request.method === method && request.url === url)
    .map((request) => request.rawBody);
}

async function unlockedPage(page: Page, world: World): Promise<TestOwner> {
  const owner = seedOwner(world);
  await openCache(page, world);
  await unlock(page, owner.passphrase);
  return owner;
}

for (const role of ["reader", "developer"]) {
  test(`a verified request is added as ${role}, then marked, then the vault is saved`, async ({
    page,
    world,
  }) => {
    const id = addJoinRequest(world, "dave");
    const owner = await unlockedPage(page, world);
    const row = page.locator(JOIN_PANEL).getByRole("row", { name: /dave/u });
    await expect(row).toContainText("verified");
    await expect(page.getByTestId("approve-command")).toHaveCount(0);
    await expect(page.locator("#join-requests-badge")).toHaveText("1 pending");
    if (role !== "reader") {
      await row.getByLabel("Role for dave").selectOption(role);
    }

    await page.getByRole("button", { name: ADD }).click();
    await expect(page.locator("#join-requests-message")).toContainText("Added dave");

    expect(cacheChanges(world), "roster first, then the marks, then the vault").toEqual([
      `PUT ${rosterPath()}`,
      `POST ${statePath(id)}`,
      `PUT ${vaultPath()}`,
    ]);
    const [roster] = requestTo(world, "PUT", rosterPath());
    const published = describeRoster(owner, roster ?? new Uint8Array());
    expect(published.version).toBe(2);
    expect(published.members).toEqual([
      { label: "founder", role: "owner" },
      { label: "dave", role: role },
    ]);
    const putHeaders = world.api.requests.find((r) => r.method === "PUT" && r.url === rosterPath());
    expect(putHeaders?.headers["if-match"]).toBe('"v1"');
    expect(JSON.parse(requestTo(world, "POST", statePath(id))[0]?.toString("utf8") ?? "")).toEqual({
      state: "approved",
    });
    const stored = world.api.state.vault;
    expect(stored?.version, "the next vault version").toBe(2);
    expect(highWaterOf(owner, new Uint8Array(stored?.bytes ?? [])), "the mark is raised").toBe(2);
    await expect(page.locator(JOIN_PANEL)).toContainText("No join request is waiting.");
    await expect(page.locator("#join-requests-badge")).toBeHidden();
  });
}

test("a token signed by another key or bound to another device is rejected and never added", async ({
  page,
  world,
}) => {
  const forged = addJoinRequest(world, "mallory", "wrong-key");
  const replayed = addJoinRequest(world, "eve", "wrong-nonce");
  const good = addJoinRequest(world, "dave");
  const owner = await unlockedPage(page, world);

  const panel = page.locator(JOIN_PANEL);
  await expect(panel.getByRole("row", { name: /mallory/u })).toContainText("rejected:");
  await expect(panel.getByRole("row", { name: /eve/u })).toContainText("rejected:");
  await expect(panel.getByRole("row", { name: /dave/u })).toContainText("verified");
  await expect(panel.getByRole("row", { name: /mallory/u }).getByRole("combobox")).toHaveCount(0);

  await page.getByRole("button", { name: ADD }).click();
  await expect(page.locator("#join-requests-message")).toContainText("Added dave");

  const [roster] = requestTo(world, "PUT", rosterPath());
  const labels = describeRoster(owner, roster ?? new Uint8Array()).members.map((m) => m.label);
  expect(labels).toEqual(["founder", "dave"]);
  expect(world.api.state.decisions).toEqual(
    new Map([
      [forged, "rejected"],
      [replayed, "rejected"],
      [good, "approved"],
    ]),
  );
});

test("when no request verifies there is nothing to add and nothing is sent", async ({
  page,
  world,
}) => {
  addJoinRequest(world, "mallory", "wrong-key");
  await unlockedPage(page, world);

  await expect(page.locator(JOIN_PANEL).getByRole("row", { name: /mallory/u })).toContainText(
    "rejected:",
  );
  await expect(page.getByRole("button", { name: ADD })).toBeDisabled();
  expect(cacheChanges(world)).toEqual([]);
});

test("a roster swapped for a stranger's is refused when the panel loads", async ({
  page,
  world,
}) => {
  const owner = seedOwner(world);
  addJoinRequest(world, "dave");
  world.api.state.roster = Buffer.from(strangerRoster());
  await openCache(page, world);
  await unlock(page, owner.passphrase);

  await expect(page.locator("[data-state=refused]")).toContainText(
    "not signed by this cache's owner key",
  );
  await expect(page.getByRole("button", { name: ADD })).toHaveCount(0);
  expect(cacheChanges(world)).toEqual([]);
});

test("a roster swapped after the page showed the requests is refused, and no PUT is sent", async ({
  page,
  world,
}) => {
  addJoinRequest(world, "dave");
  await unlockedPage(page, world);
  await expect(page.locator(JOIN_PANEL).getByRole("row", { name: /dave/u })).toContainText(
    "verified",
  );
  world.api.state.roster = Buffer.from(strangerRoster());

  await page.getByRole("button", { name: ADD }).click();

  await expect(page.locator("#join-requests-message")).toContainText(
    "not signed by this cache's owner key",
  );
  expect(cacheChanges(world)).toEqual([]);
});

test("a login configuration that names another issuer changes nothing", async ({ page, world }) => {
  const stray: string[] = [];
  await page.route("https://evil.example.test/**", async (route) => {
    stray.push(route.request().url());
    await route.abort();
  });
  seedOwner(world);
  addJoinRequest(world, "dave");
  const { passphrase } = seedOwner(world);
  await page.goto(`${world.origin}/app/?tenant=t_2h8k4m6p9q1r3s5t7v0w2x4y6z`);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL(`${world.origin}/app/caches/`);
  world.api.state.loginConfig = { issuer: "https://evil.example.test", clientId: "evil" };
  await page.getByRole("link", { name: "Monorepo main" }).click();
  await unlock(page, passphrase);

  await expect(page.locator(JOIN_PANEL).getByRole("row", { name: /dave/u })).toContainText(
    "verified",
  );
  const urls = world.joinIdp.requests.map((request) => request.url);
  expect(urls).toContain("https://join-idp.example.test/.well-known/openid-configuration");
  expect(urls).toContain("https://join-idp.example.test/keys");
  expect(stray, "no request goes to the issuer the server named").toEqual([]);
});

test("neither the passphrase nor the identity is in any request", async ({ page, world }) => {
  const seen: string[] = [];
  page.on("request", (request) => {
    seen.push(
      JSON.stringify({ url: request.url(), headers: request.headers(), body: request.postData() }),
    );
  });
  addJoinRequest(world, "dave");
  const owner = await unlockedPage(page, world);
  await page.getByRole("button", { name: ADD }).click();
  await expect(page.locator("#join-requests-message")).toContainText("Added dave");

  for (const request of world.api.requests) {
    seen.push(
      JSON.stringify({
        url: request.url,
        headers: request.headers,
        body: request.rawBody.toString("latin1"),
      }),
    );
  }
  for (const request of world.joinIdp.requests) {
    seen.push(JSON.stringify(request));
  }
  expect(seen.length, "the page made requests").toBeGreaterThan(10);
  const secrets = [owner.passphrase, Buffer.from(owner.passphrase).toString("base64")];
  for (const text of seen) {
    for (const secret of secrets) {
      expect(text).not.toContain(secret);
    }
    expect(text.toLowerCase()).not.toContain("oxabl-cache-identity-");
  }
  expect(seen.some((text) => text.includes("/vault"))).toBe(true);
});

for (const status of [409, 412]) {
  test(`a stale roster (${String(status)}) runs the pass once more, and a second miss stops`, async ({
    page,
    world,
  }) => {
    world.api.state.staleStatus = status;
    const id = addJoinRequest(world, "dave");
    await unlockedPage(page, world);
    world.api.state.rosterConflicts = 1;

    await page.getByRole("button", { name: ADD }).click();
    await expect(page.locator("#join-requests-message")).toContainText("Added dave");
    expect(cacheChanges(world)).toEqual([
      `PUT ${rosterPath()}`,
      `PUT ${rosterPath()}`,
      `POST ${statePath(id)}`,
      `PUT ${vaultPath()}`,
    ]);
  });

  test(`two stale answers (${String(status)}) stop with a message and add no one`, async ({
    page,
    world,
  }) => {
    world.api.state.staleStatus = status;
    addJoinRequest(world, "dave");
    await unlockedPage(page, world);
    world.api.state.rosterConflicts = 2;

    await page.getByRole("button", { name: ADD }).click();
    await expect(page.locator("#join-requests-message")).toContainText("published a roster twice");
    expect(cacheChanges(world)).toEqual([`PUT ${rosterPath()}`, `PUT ${rosterPath()}`]);
    expect(world.api.state.decisions.size).toBe(0);
    await expect(page.getByRole("button", { name: ADD })).toBeEnabled();
  });
}

test("a discovery document that names another issuer is not trusted", async ({ page, world }) => {
  world.joinIdp.behaviour.discoveryIssuer = "https://other.example.test";
  addJoinRequest(world, "dave");
  await unlockedPage(page, world);

  await expect(page.locator(JOIN_PANEL)).toContainText("names another issuer than the vault pins");
  await expect(page.locator(JOIN_PANEL).getByRole("row", { name: /dave/u })).toContainText(
    "not checked",
  );
  await expect(page.getByRole("button", { name: ADD })).toBeDisabled();
  expect(world.joinIdp.requests.map((request) => request.url)).not.toContain(
    "https://join-idp.example.test/keys",
  );
  expect(cacheChanges(world)).toEqual([]);
});

test("a key address that is not https is not followed", async ({ page, world }) => {
  world.joinIdp.behaviour.jwksUri = "http://join-idp.example.test/keys";
  addJoinRequest(world, "dave");
  await unlockedPage(page, world);

  await expect(page.locator(JOIN_PANEL)).toContainText("key address is not https");
  await expect(page.getByRole("button", { name: ADD })).toBeDisabled();
  expect(world.joinIdp.requests.map((request) => request.url)).toEqual([
    "https://join-idp.example.test/.well-known/openid-configuration",
  ]);
  expect(cacheChanges(world)).toEqual([]);
});

test("a request list too large for the owner module is refused", async ({ page, world }) => {
  addJoinRequest(world, "dave", "oversized");
  await unlockedPage(page, world);

  await expect(page.locator("[data-state=refused]")).toContainText(
    "a list the owner module can read",
  );
  await expect(page.getByRole("button", { name: ADD })).toHaveCount(0);
  expect(cacheChanges(world)).toEqual([]);
});
