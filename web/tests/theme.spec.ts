import type { Locator, Page } from "@playwright/test";
import { expect, test } from "./support/fixtures.ts";
import { homeUrl } from "./support/flows.ts";

const THEME_KEY = "oxabl-cache.theme";

async function isDark(page: Page): Promise<boolean> {
  return page.evaluate(() => document.documentElement.classList.contains("dark"));
}

/** The paper colour as the browser resolves it, which differs between the two themes. */
async function paper(page: Page): Promise<string> {
  return page.evaluate(() => getComputedStyle(document.body).backgroundColor);
}

async function storedTheme(page: Page): Promise<string | null> {
  return page.evaluate((key) => window.sessionStorage.getItem(key), THEME_KEY);
}

function mode(page: Page, name: "Auto" | "Light" | "Dark"): Locator {
  return page
    .getByRole("radiogroup", { name: "Colour theme" })
    .first()
    .getByRole("radio", { name, exact: true });
}

test("Auto follows the system, including a change in the middle of the visit", async ({
  page,
  world,
}) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto(homeUrl(world));
  await expect(mode(page, "Auto")).toBeChecked();
  expect(await isDark(page)).toBe(true);
  const dark = await paper(page);

  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(async () => isDark(page)).toBe(false);
  expect(await paper(page)).not.toBe(dark);
  expect(await storedTheme(page)).toBeNull();
});

test("Light sticks across a reload while the system is dark", async ({ page, world }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto(homeUrl(world));
  await mode(page, "Light").click();
  expect(await isDark(page)).toBe(false);

  await page.reload();
  expect(await isDark(page)).toBe(false);
  await expect(mode(page, "Light")).toBeChecked();
  expect(await storedTheme(page)).toBe("light");
});

test("Dark sticks across a reload while the system is light, and is there at first paint", async ({
  page,
  world,
}) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto(homeUrl(world));
  await mode(page, "Dark").click();
  expect(await isDark(page)).toBe(true);

  // The head script settles the theme before the page script runs, so a load that stops before
  // the deferred script still has the dark material.
  await page.route("**/_astro/*.js", async (route) => route.abort());
  await page.reload();
  expect(await isDark(page)).toBe(true);
  await page.unroute("**/_astro/*.js");
  await page.reload();
  await expect(mode(page, "Dark")).toBeChecked();
});

test("Auto hands the choice back to the system", async ({ page, world }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto(homeUrl(world));
  await mode(page, "Dark").click();
  expect(await storedTheme(page)).toBe("dark");

  await mode(page, "Auto").click();
  expect(await storedTheme(page)).toBeNull();
  expect(await isDark(page)).toBe(false);

  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(async () => isDark(page)).toBe(true);
  await page.reload();
  expect(await isDark(page)).toBe(true);
  await expect(mode(page, "Auto")).toBeChecked();
});

test("the arrow keys move the choice and the focus together", async ({ page, world }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto(homeUrl(world));
  await mode(page, "Auto").focus();
  await page.keyboard.press("ArrowRight");
  await expect(mode(page, "Light")).toBeChecked();
  await expect(mode(page, "Light")).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await expect(mode(page, "Dark")).toBeChecked();
  expect(await isDark(page)).toBe(true);
});

test("below 640px the theme control and the links are in the menu panel", async ({
  page,
  world,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(homeUrl(world));
  await expect(page.locator("[data-theme-control]")).toHaveCount(2);
  await expect(page.locator("#menu-panel")).toBeHidden();
  await page.getByRole("button", { name: "Open menu" }).click();
  await expect(page.locator("#menu-panel")).toBeVisible();
  await page.locator("#menu-panel").getByRole("radio", { name: "Dark" }).click();
  expect(await isDark(page)).toBe(true);
  await page.getByRole("button", { name: "close", exact: true }).click();
  await expect(page.locator("#menu-panel")).toBeHidden();

  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(page.getByRole("button", { name: "Open menu" })).toBeHidden();
});
