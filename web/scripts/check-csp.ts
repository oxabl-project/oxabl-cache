// Fails when the built site could not run under the dashboard's Content-Security-Policy and
// Trusted Types: inline script or style, `style=` and `on*=` attributes, `javascript:` URLs,
// third-party addresses, forms, frames, and code that assigns HTML strings or evaluates text.
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";

const FILES_MAX = 10_000;
const TAG =
  /<\s*([a-zA-Z][\w:-]*)((?:\s+[^\s"'<>/=]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'<>]+))?)*)\s*\/?>/gu;
const ATTRIBUTE = /([^\s"'<>/=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'<>]+)))?/gu;
const URL_ATTRIBUTES = new Set(["src", "href", "action", "formaction", "poster", "data", "srcset"]);
const FORBIDDEN_TAGS = new Set([
  "style",
  "iframe",
  "frame",
  "frameset",
  "object",
  "embed",
  "form",
  "base",
]);
const FORBIDDEN_CODE: readonly (readonly [RegExp, string])[] = [
  [/\.(?:innerHTML|outerHTML)\s*=(?!=)/u, "assigns an HTML string (innerHTML or outerHTML)"],
  [/\binsertAdjacentHTML\b/u, "calls insertAdjacentHTML"],
  [/\bdocument\.write(?:ln)?\s*\(/u, "calls document.write"],
  [/\beval\s*\(/u, "calls eval"],
  [/\bnew\s+Function\b/u, "constructs a Function from text"],
  [/\.srcdoc\s*=(?!=)/u, "assigns srcdoc"],
  [/\blocalStorage\b/u, "uses localStorage"],
  [/\bdocument\.cookie\b/u, "uses cookies"],
];

// The file types the server serves. It refuses to start on any other, so the build must not make one.
const SERVED_EXTENSIONS = new Set([
  ".html",
  ".js",
  ".mjs",
  ".css",
  ".json",
  ".webmanifest",
  ".wasm",
  ".svg",
  ".png",
  ".ico",
  ".woff2",
  ".txt",
]);

function attributesOf(source: string): Map<string, string> {
  const found = new Map<string, string>();
  for (const match of source.matchAll(ATTRIBUTE)) {
    const name = (match[1] ?? "").toLowerCase();
    found.set(name, match[2] ?? match[3] ?? match[4] ?? "");
  }
  return found;
}

function isExternal(value: string): boolean {
  return /^(?:[a-z][a-z0-9+.-]*:)?\/\//iu.test(value.trim());
}

function isScriptUrl(value: string): boolean {
  return /^\s*(?:javascript|data|vbscript):/iu.test(value) && !/^\s*data:image\//iu.test(value);
}

function checkTag(name: string, attributes: Map<string, string>): string[] {
  const problems: string[] = [];
  if (FORBIDDEN_TAGS.has(name)) {
    problems.push(`<${name}> is not allowed`);
  }
  if (name === "script" && !attributes.has("src")) {
    problems.push("inline <script> without src");
  }
  if (name === "meta" && attributes.get("http-equiv") !== undefined) {
    problems.push("<meta http-equiv> is not allowed; the server sets headers");
  }
  for (const [attribute, value] of attributes) {
    if (attribute === "style") {
      problems.push("style= attribute");
    } else if (attribute.startsWith("on")) {
      problems.push(`${attribute}= event handler attribute`);
    } else if (URL_ATTRIBUTES.has(attribute) && isScriptUrl(value)) {
      problems.push(`${attribute}= holds a script URL`);
    } else if (URL_ATTRIBUTES.has(attribute) && isExternal(value)) {
      problems.push(`${attribute}= points to another origin (${value})`);
    }
  }
  return problems;
}

export function checkHtml(text: string): string[] {
  const withoutComments = text.replaceAll(/<!--[\s\S]*?-->/gu, "");
  const problems: string[] = [];
  for (const match of withoutComments.matchAll(TAG)) {
    problems.push(...checkTag((match[1] ?? "").toLowerCase(), attributesOf(match[2] ?? "")));
  }
  return problems;
}

export function checkCode(text: string): string[] {
  return FORBIDDEN_CODE.filter(([pattern]) => pattern.test(text)).map(([, message]) => message);
}

export function checkCss(text: string): string[] {
  const problems: string[] = [];
  if (/@import\b/u.test(text)) {
    problems.push("@import in CSS");
  }
  if (/url\(\s*["']?(?:[a-z]+:)?\/\//iu.test(text)) {
    problems.push("url() to another origin in CSS");
  }
  return problems;
}

function listFiles(root: string): string[] {
  const files: string[] = [];
  const pending = [root];
  for (const directory of pending) {
    for (const entry of readdirSync(directory)) {
      const file = path.join(directory, entry);
      if (statSync(file).isDirectory()) {
        pending.push(file);
      } else {
        files.push(file);
      }
      if (files.length + pending.length > FILES_MAX) {
        throw new Error(`more than ${String(FILES_MAX)} files under ${root}`);
      }
    }
  }
  return files;
}

function checkFile(file: string): string[] {
  const extension = path.extname(file);
  if (!SERVED_EXTENSIONS.has(extension)) {
    return [`file type "${extension}" is not one the server serves`];
  }
  const text = readFileSync(file, "utf8");
  if (file.endsWith(".html")) {
    return checkHtml(text);
  }
  if (file.endsWith(".js") || file.endsWith(".mjs")) {
    return checkCode(text);
  }
  if (file.endsWith(".css")) {
    return checkCss(text);
  }
  return [];
}

function main(): void {
  const root = process.argv[2];
  if (root === undefined) {
    throw new Error("usage: check-csp.ts <dist directory>");
  }
  const files = listFiles(root);
  if (!files.some((file) => file.endsWith(".html"))) {
    throw new Error(`no HTML under ${root}: build the site first`);
  }
  let failures = 0;
  for (const file of files) {
    for (const problem of checkFile(file)) {
      process.stderr.write(`${file}: ${problem}\n`);
      failures += 1;
    }
  }
  if (failures > 0) {
    process.stderr.write(`${String(failures)} CSP problem(s)\n`);
    process.exitCode = 1;
    return;
  }
  process.stdout.write(`CSP check passed for ${String(files.length)} files in ${root}\n`);
}

if (import.meta.main) {
  main();
}
