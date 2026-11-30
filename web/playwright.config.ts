import { defineConfig } from "@playwright/test";

const executablePath = process.env["OXABL_WEB_CHROMIUM"];
if (executablePath === undefined || executablePath === "") {
  throw new Error("OXABL_WEB_CHROMIUM is not set: run the tests inside `nix develop`.");
}

export default defineConfig({
  testDir: "tests",
  testMatch: "**/*.spec.ts",
  timeout: 30_000,
  expect: { timeout: 10_000 },
  fullyParallel: true,
  forbidOnly: true,
  retries: 0,
  reporter: [["list"]],
  use: {
    browserName: "chromium",
    launchOptions: { executablePath },
    permissions: ["clipboard-read", "clipboard-write"],
    trace: "off",
  },
});
