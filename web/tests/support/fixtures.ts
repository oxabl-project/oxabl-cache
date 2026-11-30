import { expect, type Page, test as base } from "@playwright/test";
import { startWorld, type World } from "./site.ts";

interface Fixtures {
  world: World;
  page: Page;
}

const VIOLATION_MARKER = "CSP-VIOLATION";

/** Reports a policy violation as a console error, which the fixture below collects. */
const REPORT_VIOLATIONS = `
document.addEventListener("securitypolicyviolation", (event) => {
  console.error("${VIOLATION_MARKER} " + event.violatedDirective + " " + event.blockedURI);
});
`;

function isPolicyProblem(text: string): boolean {
  return (
    text.includes(VIOLATION_MARKER) ||
    text.includes("Content Security Policy") ||
    text.includes("Trusted Type") ||
    text.includes("TrustedHTML") ||
    text.includes("TrustedScript")
  );
}

/** The faces of the page that did not load, by family and status, in the document now showing. */
async function failedFonts(page: Page): Promise<string[]> {
  if (page.isClosed()) {
    return [];
  }
  return page.evaluate(() =>
    [...document.fonts]
      .filter((face) => face.status === "error")
      .map((face) => `${face.family} (${face.status})`),
  );
}

/**
 * Every test starts its own world, and fails on any CSP, Trusted Types or page error, and on a
 * font that is blocked, answered with an error status, or that the browser could not decode.
 */
export const test = base.extend<Fixtures>({
  world: async ({ browserName }, use) => {
    expect(browserName).toBe("chromium");
    const world = await startWorld();
    await use(world);
    await world.close();
  },
  page: async ({ page, world }, use) => {
    const problems: string[] = [];
    page.on("console", (message) => {
      if (isPolicyProblem(message.text())) {
        problems.push(message.text());
      }
    });
    page.on("pageerror", (error) => {
      problems.push(`page error: ${error.message}`);
    });
    page.on("requestfailed", (request) => {
      // A navigation cancels the fonts of the page it leaves; the new page asks for its own.
      const reason = request.failure()?.errorText ?? "unknown";
      if (request.resourceType() === "font" && reason !== "net::ERR_ABORTED") {
        problems.push(`font request failed: ${request.url()} ${reason}`);
      }
    });
    page.on("response", (response) => {
      if (response.request().resourceType() === "font" && !response.ok()) {
        problems.push(`font answered ${String(response.status())}: ${response.url()}`);
      }
    });
    await page.addInitScript(REPORT_VIOLATIONS);
    await world.joinIdp.install(page);
    await use(page);
    problems.push(...(await failedFonts(page)).map((font) => `font did not load: ${font}`));
    expect(problems, "the browser reported CSP, Trusted Types, script or font errors").toEqual([]);
  },
});

export { expect };
