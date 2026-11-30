# TigerStyle in the web dashboard

This is the coding style for TypeScript under `web/`. It adapts TigerStyle, the style of TigerBeetle, to a browser app that holds a session token and, later, an owner key. The Rust versions are the `tigerstyle` skill and the oxabl `docs/TIGER_STYLE.md`. This page keeps what carries over to TypeScript and says what holds each rule.

The design goals have an order: **safety, then performance, then developer experience**. When two options are open, take the one that makes a wrong program harder to write. Say why in the code or in the commit.

Each rule names what holds it: a compiler flag, a lint rule, a test, or review. A rule that only review holds is still a rule. `pnpm check` runs every check, and CI runs the same list.

## Safety

### Secrets

The page holds a session token. An owner who unlocks the owner key puts it in a worker, never in the page. A leak ends the trust model, so these rules come first.

- The session token lives in `sessionStorage` and nowhere else: not in `localStorage`, not in a cookie, not in a URL, not in a log. _Held by:_ oxlint `no-restricted-globals`, `no-restricted-properties` (`localStorage`, `cookie`) and `no-console`, and the sign-in test, which asserts that no request URL and no page address carries the token.
- The PKCE verifier, `state` and `nonce` live in `sessionStorage` until the callback takes them, and the callback removes them first. A callback address works once. _Held by:_ the "works once" test.
- Decode only the fields a page uses. The join-request route sends each person's raw ID token; `JoinRequest` has no field for it and no decoder reads it. A policy's value goes out in one request and is never shown, stored or logged. The one exception is the join-request list, which the page hands to the owner worker as one opaque text and never parses. _Held by:_ the join and policy tests, which look for the token and the value in the page, in storage and in every answer.
- The owner key and the vault passphrase never reach the page. Only the owner worker (`src/worker/`) imports the WebAssembly build, and it holds at most one opened vault. The page sends the passphrase once, in `open`, clears the field first, and keeps no copy. A worker call has a timeout that ends the worker, and a message has a size bound. The issuer whose keys check a join request is the one the vault pins, never one the server names. _Held by:_ the owner tests, which record every request the page makes and look for the passphrase and the identity in them, and the test that gives the server another issuer. The size bound is held by the test with an oversized request list; the timeout by review.
- A worker starts only through a Trusted Types policy that accepts the built worker's address and nothing else. _Held by:_ the browser tests, which serve the site with the production policy and fail on any violation.
- Never put a secret in an error message or an assertion message. A failure names the step, not the value. _Held by:_ review.
- No inline script, no inline style, no `on*=` attribute, no HTML string, no `eval`. The server sends a strict Content Security Policy with Trusted Types, so such code fails to run. The one script that must run before the first paint, `public/theme-init.js`, is a file in the head. _Held by:_ `scripts/check-csp.ts` on the built site; oxlint `no-restricted-properties` (`innerHTML`, `outerHTML`, `insertAdjacentHTML`), `no-eval`, `no-implied-eval`, `no-new-func` and `no-script-url`; and the browser tests, which serve the site with the production policy and fail on any violation the browser reports.
- Build DOM with `el()` from `src/lib/dom.ts` and `textContent`. Text from the server or the identity provider is never markup. _Held by:_ the rules above, review.
- No third-party request: no font, no script, no stylesheet, no analytics. The fonts are woff2 files that the build copies into `dist/`. _Held by:_ `scripts/check-csp.ts` (other origins in `src`, `href`, `action`), the policy itself (`font-src 'self'`), and the test fixture, which fails on a blocked font.

### Limits

- Put a limit on everything. Every loop, retry, poll, queue, array, string and response has a named upper bound, in `src/lib/limits.ts` or in a named constant beside its use, and the code checks it.
- A request has a timeout (`REQUEST_TIMEOUT_MS`). A response has a size bound (`RESPONSE_BYTES_MAX`). A decoded array has an item bound (`ARRAY_ITEMS_MAX`). A pending sign-in has an age bound (`PENDING_SIGNIN_AGE_SECONDS_MAX`).
- The read-only shell has no retry and no poll. A failed read shows as a failure, and the person reloads. A retry or a poll added later states its count or its period and its stop condition in a named constant, and a test covers the stop.
- A timer is bounded by the session expiry and by `SESSION_TIMER_MS_MAX`.
- _Held by:_ oxlint `max-depth` and `max-nested-callbacks`, the checks above, review for new loops.

### Types and parsing

- **Parse, don't validate.** Every JSON value from the network goes through a hand-written decoder in `src/lib/decode.ts`, `protocol.ts` or `tenant.ts`. A decoder returns a typed value or a `DecodeError` that names the path. Nothing reads a field from an `unknown` any other way, and `JSON.parse` is called in one place (`parseJson`). _Held by:_ oxlint `no-unsafe-*`, `no-explicit-any` and `consistent-type-assertions` with `never`, and review.
- No `any`. No non-null assertion (`!`). No `as` cast: a runtime check narrows, or a decoder produces the type. No `@ts-ignore`, `@ts-expect-error` or lint-disable comment. _Held by:_ oxlint `no-explicit-any`, `no-non-null-assertion`, `consistent-type-assertions` and `ban-ts-comment`, and `scripts/check-suppressions.ts`.
- The compiler runs with every strictness flag: `astro/tsconfigs/strictest`, plus `noPropertyAccessFromIndexSignature`, `noUncheckedSideEffectImports`, `erasableSyntaxOnly`, `verbatimModuleSyntax` and `useUnknownInCatchVariables`. A new flag comes in on the first day. _Held by:_ `astro check`.
- Conditions are explicit: no truthy checks on strings, numbers or objects. _Held by:_ oxlint `strict-boolean-expressions` and `no-unnecessary-condition`.
- A `switch` over a union covers every case. _Held by:_ oxlint `switch-exhaustiveness-check`.
- Every promise is awaited, returned or marked with `void`. _Held by:_ oxlint `no-floating-promises` and `no-misused-promises`.
- Pass options at the call site. Do not lean on a default for a setting that changes the result: every `fetch` sets `cache`, `credentials`, `referrerPolicy` and a `signal`. _Held by:_ review.

### Assertions and errors

An assertion finds a programmer error. An operating error, such as a server that does not answer, is not an assertion: handle it.

- Programmer errors use `assert(condition, message)` from `src/lib/assert.ts`. It throws, and it stays on in the built site. Assert arguments, preconditions and what the page's markup promises (`requireElement`). Write one assertion for each condition.
- Operating errors are values: `Result<T, E>` from `src/lib/result.ts`. A function that can fail for a reason outside the program returns a `Result` and does not throw. A function that cannot fail does not return one.
- Handle every error. An empty `catch` is allowed only where the failure has one defined meaning (the clipboard refused, so say so), and then the block does that.
- Fail closed. A decode error, an absent session or an unknown state is "not established", never a pass. A 401 anywhere drops the session. A state or a nonce that differs refuses the sign-in.
- _Held by:_ the sign-in tests (state, nonce, 401, expiry), review.

### Control flow and size

- Simple, explicit control flow. No recursion unless a depth limit is stated and checked.
- Split a compound condition into nested `if` and `else` where it hides a case. State an invariant positively.
- A function has at most 70 lines and at most 5 parameters. Keep the branches in the parent and move straight-line work into pure helpers. A file has at most 400 lines. _Held by:_ oxlint `max-lines-per-function`, `max-params`, `max-lines` and `complexity`.
- No hidden globals. A module holds no mutable state at the top level. A function takes what it needs (`storage`, `origin`, `nowSeconds`) as an argument, or through the `App` value that an entry module builds once. _Held by:_ review. The entry modules and `app.ts` are the only files that touch `window`.
- Declare a variable where it is first used. Do not copy a value into a second variable.

## Performance

- Sketch the cost before you build. The shell makes one round trip for each panel, in parallel, and nothing blocks the first paint. A page that adds a list says how many rows it can hold and bounds the decoder to match.
- The network is the slowest resource: batch what the server batches, and never fetch in a loop. A page with a loop over requests needs a bound and a reason. _Held by:_ oxlint `no-await-in-loop`.
- The built site has content-hashed files and no third-party code. The dependency tree is small on purpose: the page holds secrets, so every package is a place to leak them. A new dependency needs a written reason in the commit. There are no runtime dependencies today; every package in `package.json` is a build or test tool.
- Tailwind v4 (`tailwindcss`, `@tailwindcss/vite`) and the three font packages (`@fontsource-variable/ibm-plex-sans`, `@fontsource/michroma`, `@fontsource/ibm-plex-mono`) are build-time and asset-only, at the exact versions oxabl.org pins. They leave CSS and woff2 files in `dist/` and no JavaScript. That is acceptable on a page that holds an owner key because nothing they add runs in the browser: no script from them reaches the page, and `check:csp` fails on any other origin. The Martian Mono chrome subset (`src/assets/fonts/`) is vendored from oxabl.org with its README.

## Developer experience

### Names

- Find the correct nouns and verbs. Do not abbreviate: `source` and `target`, not `src` and `dst`.
- Put units and qualifiers last, with the most important word first: `expiresAtSeconds`, `sizeBytes`, `REQUEST_TIMEOUT_MS`, `ARRAY_ITEMS_MAX`. A bare `time`, `size` or `timeout` is a bug waiting.
- A time from the server is unix seconds (`…AtSeconds`). A time in the browser is milliseconds (`…Ms`). Convert on purpose, in one place.
- An id has its prefix in its decoder (`tenantId`, `cacheId`). A string that holds a secret has `token`, `verifier` or `key` in its name.
- Name a helper after its caller.

### Structure

- Pages are static Astro components. Behaviour is plain TypeScript in `src/entry/`, one module for each page. Views in `src/views/` build DOM from typed values and know nothing of the network.
- Put the public things at the top of a file and the helpers below. A module holds what its name says: `oidc.ts` is the protocol, `signin.ts` is the flow, `session.ts` is storage.
- A Svelte island, or any component framework, needs a written reason that Astro and plain TypeScript cannot do the job. There is none today.
- Two parameters of the same type can be mixed up: take an object with named fields. _Held by:_ oxlint `max-params`, review.

### Text

- A comment is a sentence that says why. A doc comment says what an item is or guarantees. No comment narrates the code, and none records history.
- Commit messages explain. Use conventional commits.
- Run `pnpm fmt`. oxfmt formats with a 100-column limit. CI runs `pnpm fmt:check`.

### Tests

- Tests are black box. A Playwright test drives the built site in Chromium against fakes of the environment: a cache server and identity providers, written as small Node servers in `tests/support/`. A test never imports from `src/`. The one exception is `src/wasm/`, the WebAssembly build that `pnpm wasm` makes: the test support loads it in Node to make real owners and devices, and to check the roster and the vault the page published.
- The fakes enforce the contract. The identity provider checks the PKCE challenge, the redirect address and the client id. The cache server answers real status codes and the error envelope. A fake that accepts anything makes a test that cannot fail.
- The browser reports every CSP, Trusted Types and script error, and the fixture fails the test on any.
- After you write a test or a guard, break what it protects and check that it goes red and names the failing assertion. Record the break in the pull request.
- Never weaken a check to make it pass: no lint rule turned off, no skipped test, no loosened assertion.

## Look

The visual design is oxabl.org's, as its `DESIGN.md` states it. The dashboard does not make its own. A change here follows a law there, or amends the law there first.

- **Tokens.** `src/styles/global.css` copies oxabl.org's token blocks, type roles and base layer with the same names and values. It drops what the dashboard cannot use (Monaco, the hero, the pipeline, the syntax palette). A new colour or a new size is not added here; `--warn` is oxabl.org's, copied in for the usage bar.
- **Faces.** Michroma for the wordmark, Martian Mono (the chrome subset) for labels, table headers, readouts and badges, IBM Plex Sans for prose, IBM Plex Mono for ids, keys, descriptors, commands and `cache.toml`. The `@font-face` rules load the Latin woff2 files of the packages by path, not through the package stylesheets, because those add `woff` fallbacks and the server serves only `woff2` (`check:csp` fails on any other type).
- **Loading the faces.** `layouts/Page.astro` preloads the faces of the first paint, with the `?url` import of each file, so the address is the hashed one the stylesheet names. A signed-in page preloads the code face too. A face that is preloaded and not used, or used and not preloaded, or fetched twice (a preload without `crossorigin`), is a bug. Every `@font-face` is `font-display: optional`: a face that is ready in the first 100 ms is used, and a late one waits for the next page, so no text changes shape after it is painted (`swap` would repaint the page in the new face and `block` hides the text). Each face has a stand-in rule (`IBM Plex Sans Fallback` and the like) that scales a system face with `size-adjust`, `ascent-override`, `descent-override` and `line-gap-override`. Run `node scripts/measure-fallback-faces.ts` when a face or its version changes: it prints the rules and fails when a stand-in differs from its face by more than 0.1%. _Held by:_ `tests/fonts.spec.ts` (the preloads, one fetch for each file, and a page laid out in the stand-ins boxes within 1px of the same page in the real faces) and `tests/load.spec.ts`.
- **Layout.** Nothing on a page moves after it is painted. The rules: a panel that waits for the server stays out of the layout, and the panels of a page show together (`revealPanels` in `views/panel.ts`), in place of one static loading line; a part that arrives later goes below everything that is already visible, or inside a container whose content is replaced in that frame, and never above or beside a part that stays; a line that explains the state (the reason for a visit) is set in the same task as the state. No spinner, no skeleton: law 4 says that nothing moves on its own. _Held by:_ `tests/load.spec.ts`, which loads every page at 1280px and 390px with a delay on each API call, each font and each page script, and fails when the cumulative layout shift is above 0.001. It names the elements that moved.
- **Parts.** Chrome is 1px rules and ink on paper: no fill, shadow or radius. A primary action has an ink border. A badge is a 1px ink box in chrome type. Only `--ok` (a verified join request), `--error` (a rejected one, failures and a full cache) and `--warn` (a cache near its quota) are coloured.
- **Usage bars.** A `<meter>` is a 1px `--rule-strong` box with square corners, and its used part is a solid fill. `src/views/usage.ts` sets `data-level` and the stylesheet colours the fill: `--ink-muted` below 80% of the hard quota, `--warn` from 80%, `--error` at 100% or when live plus pending bytes reach the quota. The rule uses whole numbers, so exactly 80% is `--warn` and one byte under is not. The rule is the same in light and dark, and in Chromium (`::-webkit-meter-*-value`) and Firefox (`::-moz-meter-bar`). Firefox is not checked by a test: no Firefox runs in the nix shell. _Held by:_ `tests/usage.spec.ts`, which reads the pixels of the painted bar (`getComputedStyle` cannot read a UA pseudo-element's background). The owner key panel is a screen while it is unlocked, and nothing else is: the person touches a live key there, and law 3 reserves dark for that.
- **Theme.** `public/theme-init.js` is a render-blocking script in the head that reads the stored choice and the system preference and sets `dark` on `<html>` before the first paint. The control is wired by `src/entry/theme-control.ts` and the state logic is in `src/lib/theme.ts`. The choice lives in `sessionStorage` under `oxabl-cache.theme`: `localStorage` stays banned (above). `public/theme-init.js` has the same key. `.oxlintrc.json` turns off `import/unambiguous` for that one file, because a classic script has no import or export.
- **Menu.** Below 640px a native `<dialog>` holds the links and the theme control (`src/entry/menu.ts`). The breakpoint is in the markup (`sm:`) and in `menu.ts`, and they change together.
- _Held by:_ `tests/style.spec.ts`, `tests/theme.spec.ts`, `tests/policy.spec.ts`, `tests/load.spec.ts`, `tests/fonts.spec.ts`, `tests/usage.spec.ts`, and the font checks in the test fixture. Look at a visible change in light and dark at 1280px and 390px.

## The checks

| Script                                   | What it does                                                                                                              |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `node scripts/measure-fallback-faces.ts` | Not part of `pnpm check`. Measures the four faces and prints the fallback `@font-face` rules; run it when a face changes. |
| `pnpm wasm`                              | Builds `crates/oxabl-cache-web-crypto` to WebAssembly into `src/wasm/`. Everything below needs it.                        |
| `pnpm fmt:check`                         | oxfmt in check mode. `pnpm fmt` writes.                                                                                   |
| `pnpm lint`                              | oxlint with every category on, type-aware, `--deny-warnings`; then `scripts/check-suppressions.ts`.                       |
| `pnpm typecheck`                         | `astro check`: TypeScript with every strictness flag, and the `.astro` files.                                             |
| `pnpm build`                             | Astro static output under `dist/`, base `/app/`.                                                                          |
| `pnpm check:csp`                         | `scripts/check-csp.ts` over `dist/`: policy, other origins, and file types the server serves.                             |
| `pnpm test`                              | Playwright against `dist/`, with the Chromium of the nix shell (`OXABL_WEB_CHROMIUM`).                                    |
| `pnpm check`                             | All of the above, in CI order.                                                                                            |

The lint configuration is `.oxlintrc.json`. It turns on `correctness`, `suspicious`, `pedantic`, `perf` and `restriction`. These rules are off, each for a stated reason:

| Rule                                                                                                                 | Why it is off                                                                            |
| -------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| `import/no-relative-parent-imports`                                                                                  | The tree is small and uses `../lib/…` on purpose.                                        |
| `typescript/prefer-readonly-parameter-types`                                                                         | It flags every DOM and `Storage` parameter. The data types are already `readonly`.       |
| `oxc/no-async-await`, `eslint/no-void`, `eslint/no-undefined`, `oxc/no-optional-chaining`, `node/no-top-level-await` | Plain modern TypeScript for a browser. `void` marks a deliberate floating promise.       |
| `eslint/default-case`                                                                                                | `switch-exhaustiveness-check` is stricter.                                               |
| `eslint/require-await`                                                                                               | `typescript/require-await` replaces it, and it allows a function that returns a promise. |
| `unicorn/prefer-query-selector`                                                                                      | Elements are found by id, in one place (`requireElement`).                               |

`src/wasm/` is in the lint `ignorePatterns` and is skipped by `check-suppressions.ts`: wasm-bindgen writes it, it is git-ignored, and it carries its own lint comments.

The config also turns off `import/no-unassigned-import` and `import/unambiguous` for `.astro` files (a page script is a bare import), `import/no-default-export` for the two config files, `node/no-process-env` for the Playwright config, and `no-restricted-properties` under `tests/`, where a test reads `localStorage` and `document.cookie` to prove they are empty.

A rule is never turned off to get one file to pass. Fix the code, or change this page and explain why in the commit.
