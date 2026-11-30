// Fails when source code silences a check instead of fixing the code.
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";

const ROOTS = ["src", "tests", "scripts"];
const EXTENSIONS = new Set([".ts", ".astro", ".css"]);
const SELF = "check-suppressions.ts";
// wasm-bindgen writes this directory; it is git-ignored and carries its own lint comments.
const GENERATED = path.join("src", "wasm");
const FILES_MAX = 10_000;

const SUPPRESSIONS: readonly (readonly [RegExp, string])[] = [
  [/oxlint-disable/u, "an oxlint disable comment"],
  [/eslint-disable/u, "an eslint disable comment"],
  [/@ts-ignore/u, "a ts-ignore comment"],
  [/@ts-expect-error/u, "a ts-expect-error comment"],
  [/@ts-nocheck/u, "a ts-nocheck comment"],
  [/biome-ignore/u, "a biome ignore comment"],
];

function listFiles(root: string): string[] {
  const files: string[] = [];
  const pending = [root];
  for (const directory of pending) {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const file = path.join(directory, entry.name);
      if (entry.isDirectory()) {
        if (file !== GENERATED) {
          pending.push(file);
        }
      } else if (EXTENSIONS.has(path.extname(file)) && entry.name !== SELF) {
        files.push(file);
      }
      if (files.length + pending.length > FILES_MAX) {
        throw new Error(`more than ${String(FILES_MAX)} files under ${root}`);
      }
    }
  }
  return files;
}

function main(): void {
  let failures = 0;
  for (const file of ROOTS.flatMap((root) => listFiles(root))) {
    const text = readFileSync(file, "utf8");
    for (const [pattern, name] of SUPPRESSIONS) {
      if (pattern.test(text)) {
        process.stderr.write(`${file}: contains ${name}\n`);
        failures += 1;
      }
    }
  }
  if (failures > 0) {
    process.exitCode = 1;
  }
}

main();
