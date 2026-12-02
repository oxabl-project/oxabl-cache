# oxabl-cache app

The oxabl-cache web application: a Laravel for Rust application with an Inertia + React + TypeScript + Tailwind frontend and ui-sdk components. It is its own Cargo workspace and its own pnpm project, as `../desktop/` and `../web/` are.

## Project Layout

- `src/app.rs` — Application configuration (`Application::configure()`), migrations, auth, routing, and middleware.
- `src/routes/` — Route definitions (`web.rs`, `api.rs`, `channels.rs`).
- `src/http/handlers/` — Request handlers organized by resource.
- `src/http/middleware/` — Application middleware (including `HandleInertiaRequests`).
- `src/models/` — Database models and factories.
- `src/config/` — Application configuration structs.
- `src/console/` — Console commands.
- `src/events/` & `src/listeners/` — Application events and listeners.
- `database/migrations/` — SQL migrations.
- `resources/js/pages/` — Inertia React page components.
- `tests/` — Feature and direct component tests (`#[laravel::test]`).

## Commands

- Install frontend dependencies: `pnpm install` (never npm)
- Run tests: `cargo test` (filter by name, e.g. `cargo test posts`)
- Run app commands: `laravel <command>` (e.g. `laravel route:list`, `laravel list`, `laravel migrate`), or `cargo run -- <command>` if the `laravel` CLI is not installed
- Lint Rust: `cargo clippy --all-targets`
- Format Rust: `cargo fmt`
- Typecheck frontend: `pnpm run types:check`
- Lint/format frontend: `pnpm run check` / `pnpm run check:fix`
- Build frontend assets: `pnpm run build` (or `pnpm run build:ssr` for SSR)
- Build the WebAssembly the owner worker imports: `pnpm run wasm` (inside `nix develop`; run it before `pnpm run build`)
- Browser tests under the page's Content-Security-Policy: `pnpm run test:browser` (inside `nix develop`, after `pnpm run build`)

## Conventions

- Check the framework docs first. Never guess Laravel for Rust APIs from Laravel PHP or other Rust frameworks—use the `writing-laravel-rust-apps` skill to locate and read the exact Markdown docs for the installed `laravel-rust` version. The 0.1.2 crate does not ship its `docs/` directory, so `docs-path.sh` prints a path that does not exist: read the docs at the matching tag instead, https://github.com/laravel/rust-framework/tree/v0.1.2/docs (raw Markdown under `https://raw.githubusercontent.com/laravel/rust-framework/v0.1.2/docs/`).
- Check sibling files before adding new code and match the application's existing patterns. Be disciplined about creating new folders—organize cleanly by domain, keep a model's factory and policy in the same file as the model, and group small sets of events or listeners together rather than splitting every type into its own file.
- Keep handlers lean and resource-oriented, using standard CRUD actions (`index`, `show`, `create`, `store`, `edit`, `update`, `destroy`). When an operation doesn't fit those verbs, create a focused sub-resource handler module rather than adding custom verb functions to an existing resource.
- Write expressive, direct, idiomatic Rust. Favor clear domain names, short cohesive functions, and shallow structure over layers of indirection (no speculative repositories or abstract wrappers). Use comments sparingly—only for a non-obvious *why*, never to narrate what the code does.
- Keep tests straightforward and focused on app behavior. Write HTTP feature tests (`app.get`, `app.post`, etc.) with subsystem fakes (`queue::fake`, `mail::fake`, etc.), and test jobs, listeners, and scheduled logic directly in their own test files. Verify changes with real tests rather than throwaway scripts, and do not test framework behavior itself.

## Page lock-down

- The page runs under a strict Content-Security-Policy with Trusted Types (`src/http/middleware/page_lockdown.rs`). No code may write `innerHTML` or create an inline script or style.
- Do not use Inertia's `<Head>`, `serverHead` or progress bar: each writes `innerHTML` and fails under Trusted Types. The server renders the title.
- A worker script address goes through the `oxabl-worker` Trusted Types policy (`resources/js/owner/client.ts`). A new policy name needs the `trusted-types` directive changed too.
- A new page is added to `tests/browser/csp.spec.ts`, which fails on any policy violation.

## Skills

Load the relevant skill under `.agents/skills/` when working on these areas:

- `writing-laravel-rust-apps` — Locating version-matched framework docs, application structure, resource handlers, action functions, and Rust style.
- `database-and-models` — Models, typed queries, relationships, forward-only migrations, schema builder, and factories.
- `validation-and-input` — Typed request bodies (`Valid<T>`), query structs (`Query<T>`), authorization hooks, and custom rules.
- `auth-and-authorization` — Session/request authentication, auth pages, `#[policy]` structs, and permission checks.
- `queues-and-workflows` — Queued jobs, durable workflows, events, listeners, and scheduled tasks.
- `testing-laravel-rust-apps` — Writing feature tests, database/factory/seeder setup, faking subsystems, and testing jobs and scheduled code directly.
- `inertia-frontend` — Building Inertia v3 + React + TypeScript pages, forms, shared props, and Vite Plus assets.
- `ui-sdk` — Building interfaces from ui-sdk components, and components it does not ship from `@ui-sdk/core`. Installed with `pnpm dlx skills add vercel-labs/ui --skill ui-sdk --copy`; `skills-lock.json` records its source commit.

## ui-sdk

Before using ui-sdk, follow the `ui-sdk` skill if it's installed, and read `node_modules/@ui-sdk/react/docs/llms.txt`. To build a new component, also search `node_modules/@ui-sdk/react/docs/core.md` by heading, and read `rendering.md` next to it.

- Import each component from its own entry (`@ui-sdk/react/dialog`); there is no root import.
- For an internal link, pass Inertia's `<Link>` through a part's `render` prop, so navigation stays client-side.
- ui-sdk adds its CSS as constructed style sheets, so a Content Security Policy without `'unsafe-inline'` in `style-src` still works (`styling-and-animation.md`).
