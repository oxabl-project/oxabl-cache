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

/** Every test starts its own world, and fails on any CSP, Trusted Types or page error. */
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
    await page.addInitScript(REPORT_VIOLATIONS);
    await world.joinIdp.install(page);
    await use(page);
    expect(problems, "the browser reported CSP, Trusted Types or script errors").toEqual([]);
  },
});

export { expect };
