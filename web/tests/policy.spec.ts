import { readFile } from "node:fs/promises";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { contentSecurityPolicy } from "./support/site.ts";

const SERVER_SOURCE = path.resolve(
  import.meta.dirname,
  "../../crates/oxabl-cache-http/src/dashboard.rs",
);

/** The policy text of `policy()` in the server, with the `connect-src` sources filled in. */
function serverPolicy(source: string, connectSources: string): string {
  const call = /Ok\(format!\(\s*((?:"(?:[^"\\]|\\[\s\S])*"\s*)+)\)\)/u.exec(source);
  const literals = call?.[1];
  if (literals === undefined) {
    throw new Error(
      'policy() in dashboard.rs no longer ends in Ok(format!("…")): update this test',
    );
  }
  const joined = [...literals.matchAll(/"((?:[^"\\]|\\[\s\S])*)"/gu)]
    // A trailing backslash joins the next line and drops its indent, as Rust does.
    .map((match) => (match[1] ?? "").replaceAll(/\\\n\s*/gu, ""))
    .join("");
  return joined.replace("{sources}", connectSources);
}

test("the test server sends exactly the policy the real server sends", async () => {
  const source = await readFile(SERVER_SOURCE, "utf8");
  const origin = "https://sso.example.com";
  expect(contentSecurityPolicy([origin])).toBe(serverPolicy(source, `'self' ${origin}`));
});
