import { expect, test } from "./support/fixtures.ts";
import { expireSession, homeUrl, jsonKeys, sessionToken, signIn } from "./support/flows.ts";
import { TENANT } from "./support/data.ts";

test("sign-in ends on the caches page with a session kept only in this tab", async ({
  page,
  world,
}) => {
  await signIn(page, world);

  await expect(page.getByRole("heading", { name: "Caches" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Docs site" })).toBeVisible();

  const token = await sessionToken(page);
  expect(token, "the session token is in sessionStorage").toMatch(/^oxs_/u);
  const exchange = world.api.requests.find((request) => request.url === "/v1/auth/oidc");
  expect(exchange?.method).toBe("POST");
  expect(JSON.parse(exchange?.body ?? "{}")).toMatchObject({ tenant: TENANT });

  const authorization = world.idp.authorizations[0];
  expect(authorization?.get("code_challenge_method")).toBe("S256");
  expect(authorization?.get("client_id")).toBe(`oxabl-cache:${TENANT}`);

  const stored = await page.evaluate(() => ({
    local: window.localStorage.length,
    cookies: document.cookie,
  }));
  expect(stored).toEqual({ local: 0, cookies: "" });
  const urls = world.api.requests.map((request) => request.url).join("\n");
  expect(urls, "no URL carries the token").not.toContain(token ?? "unreachable");
  expect(page.url(), "the page address carries no token").not.toContain(token ?? "unreachable");
});

test("a callback with a different state is refused and starts no session", async ({
  page,
  world,
}) => {
  world.idp.behaviour.state = "wrong";
  await page.goto(homeUrl(world));
  await page.getByRole("button", { name: "Sign in" }).click();

  await expect(page.getByText("does not match this tab's request (state)")).toBeVisible();
  expect(await sessionToken(page)).toBeNull();
  expect(world.api.requests.filter((request) => request.url === "/v1/auth/oidc")).toEqual([]);
});

test("an ID token with a different nonce is refused and never sent to the server", async ({
  page,
  world,
}) => {
  world.idp.behaviour.nonce = "wrong";
  await page.goto(homeUrl(world));
  await page.getByRole("button", { name: "Sign in" }).click();

  await expect(page.getByText("does not match this tab's request (nonce)")).toBeVisible();
  expect(await sessionToken(page)).toBeNull();
  expect(world.api.requests.filter((request) => request.url === "/v1/auth/oidc")).toEqual([]);
});

test("a callback address works once", async ({ page, world }) => {
  await signIn(page, world);
  const callback = world.idp.callbacks[0];
  expect(callback).toBeDefined();

  await page.goto(callback ?? "");

  await expect(page.getByText("No sign-in is in progress")).toBeVisible();
  expect(world.api.requests.filter((request) => request.url === "/v1/auth/oidc")).toHaveLength(1);
});

test("a 401 from the server returns to sign-in and drops the session", async ({ page, world }) => {
  await signIn(page, world);
  await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
  world.api.revokeSessions();

  await page.getByRole("link", { name: "Monorepo main" }).click();

  await expect(page).toHaveURL(new RegExp(`^${world.origin}/app/\\?`, "u"));
  await expect(page.getByText("Your session ended. Sign in again.")).toBeVisible();
  expect(await sessionToken(page)).toBeNull();
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
});

test("a session past its expiry is dropped without a call to the server", async ({
  page,
  world,
}) => {
  await signIn(page, world);
  await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
  await expireSession(page);
  const before = world.api.requests.length;

  await page.goto(`${world.origin}/app/caches/`);

  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
  expect(await sessionToken(page)).toBeNull();
  const after = world.api.requests.slice(before);
  expect(after.filter((request) => request.authorization !== null)).toEqual([]);
});

test("sign-out revokes the session on the server and returns to sign-in", async ({
  page,
  world,
}) => {
  await signIn(page, world);
  const token = await sessionToken(page);

  await page.getByRole("button", { name: "Sign out" }).click();

  await expect(page.getByText("You are signed out.")).toBeVisible();
  const revoke = world.api.requests.find((request) => request.method === "DELETE");
  expect(revoke?.url).toBe("/v1/auth/session");
  expect(revoke?.authorization).toBe(`Bearer ${token ?? "unreachable"}`);
  expect(await sessionToken(page)).toBeNull();
});

test("a server without sign-in set up shows the not-set-up page", async ({ page, world }) => {
  world.api.state.loginConfig = null;
  await page.goto(homeUrl(world));

  await expect(page.getByRole("heading", { name: "Sign-in is not set up" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Sign in" })).toBeHidden();
  expect(world.idp.authorizations).toEqual([]);
});

test("the tenant in the address is passed to the login configuration", async ({ page, world }) => {
  await page.goto(`${world.origin}/app/?tenant=${TENANT}`);
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();

  const asked = world.api.requests.find((request) =>
    request.url.startsWith("/v1/auth/login-config"),
  );
  expect(asked?.url).toBe(`/v1/auth/login-config?tenant=${TENANT}`);
});

test("an address with a malformed tenant never reaches the server", async ({ page, world }) => {
  await page.goto(`${world.origin}/app/?tenant=oops`);

  await expect(page.getByText("not a tenant id")).toBeVisible();
  expect(world.api.requests).toEqual([]);
});

test("a single-tenant server signs in with no tenant in the address or in the exchange", async ({
  page,
  world,
}) => {
  world.api.state.singleTenant = true;

  await signIn(page, world, false);

  await expect(page.getByRole("link", { name: "Monorepo main" })).toBeVisible();
  const asked = world.api.requests.find((request) =>
    request.url.startsWith("/v1/auth/login-config"),
  );
  expect(asked?.url).toBe("/v1/auth/login-config");
  const exchange = world.api.requests.find((request) => request.url === "/v1/auth/oidc");
  expect(jsonKeys(exchange?.body ?? "{}")).toEqual(["id_token"]);
});

test("a multi-tenant server without a tenant in the address says how to get one", async ({
  page,
  world,
}) => {
  await page.goto(homeUrl(world, false));

  await expect(page.getByText("hosts several tenants")).toBeVisible();
  await expect(page.getByRole("button", { name: "Sign in" })).toBeHidden();
  expect(world.idp.authorizations).toEqual([]);
});
