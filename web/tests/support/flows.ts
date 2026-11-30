import type { Locator, Page } from "@playwright/test";
import { TENANT } from "./data.ts";
import type { World } from "./site.ts";

/** The address of the dashboard's home page. A multi-tenant server needs the tenant in it. */
export function homeUrl(world: World, withTenant = true): string {
  return withTenant ? `${world.origin}/app/?tenant=${TENANT}` : `${world.origin}/app/`;
}

/** Signs in the way a person does: open the dashboard, press the button, let the provider answer. */
export async function signIn(page: Page, world: World, withTenant = true): Promise<void> {
  await page.goto(homeUrl(world, withTenant));
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL(`${world.origin}/app/caches/`);
}

export async function sessionToken(page: Page): Promise<string | null> {
  return page.evaluate(() => {
    const text = window.sessionStorage.getItem("oxabl-cache.session");
    if (text === null) {
      return null;
    }
    const parsed: unknown = JSON.parse(text);
    if (typeof parsed === "object" && parsed !== null && "token" in parsed) {
      return typeof parsed.token === "string" ? parsed.token : null;
    }
    return null;
  });
}

/** One titled section of the cache page. */
export function panel(page: Page, title: string): Locator {
  return page.getByRole("region", { name: title, exact: true });
}

/** The keys of a JSON object body. */
export function jsonKeys(body: string): string[] {
  const parsed: unknown = JSON.parse(body);
  return typeof parsed === "object" && parsed !== null ? Object.keys(parsed) : [];
}

/** Moves the stored session's expiry into the past, as a long-idle tab would see it. */
export async function expireSession(page: Page): Promise<void> {
  await page.evaluate(() => {
    const key = "oxabl-cache.session";
    const text = window.sessionStorage.getItem(key);
    if (text === null) {
      throw new Error("there is no session to expire");
    }
    const parsed: unknown = JSON.parse(text);
    if (typeof parsed !== "object" || parsed === null) {
      throw new Error("the session is not an object");
    }
    const expired = Object.assign({}, parsed, {
      expiresAtSeconds: Math.floor(Date.now() / 1000) - 5,
    });
    window.sessionStorage.setItem(key, JSON.stringify(expired));
  });
}

/** Opens the sign-in settings page from the caches page, as a tenant admin does. */
export async function openSignInSettings(page: Page, world: World): Promise<void> {
  await signIn(page, world);
  await page.getByRole("link", { name: "Sign-in settings" }).click();
  await page.waitForURL(`${world.origin}/app/sign-in/`);
}

/** Everything in the tab's session storage, as one text. */
export async function sessionStorageText(page: Page): Promise<string> {
  return page.evaluate(() => {
    const entries: string[] = [];
    for (let index = 0; index < window.sessionStorage.length; index += 1) {
      const key = window.sessionStorage.key(index) ?? "";
      entries.push(`${key}=${window.sessionStorage.getItem(key) ?? ""}`);
    }
    return entries.join("\n");
  });
}
