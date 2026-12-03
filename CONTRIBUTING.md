# Contributing

## Code

- **Comments.** Doc comments only, and brief: say what an item is or guarantees. No comments
  that narrate code, and none about history or past behaviour. Write forward-looking code.
  The exception is a genuinely large, complex function, which may carry one explanatory comment.
- **Files stay small and scoped to their names.** Split by responsibility; a module holds what
  its name says.
- **Safety.** `unsafe_code` is forbidden workspace-wide. A crate that truly needs it opts out
  in its own `Cargo.toml` and confines it to one named module.
- **Dependencies.** Versions live in `[workspace.dependencies]`. The crate graph follows the
  diagram in `docs/architecture.md`; `scripts/check-server-deps.sh` enforces the part that
  keeps the server unable to read what it stores.

## Tests

- **No unit tests.** `#[cfg(test)]` modules do not belong in product crates. Tests are
  black-box: they drive the binaries, the HTTP API or the public client API and know nothing
  of the code. Integration tests cover large behaviours end to end, never single functions.
  Fuzzing is welcome.
- **Break it once.** After writing a test, guard or gate, break the thing it protects and
  confirm the test goes red and names the failing assertion. Record the break in the pull
  request.
- **Never weaken a check to make it pass.** No new lint ignores, skipped or deleted tests, or
  loosened assertions.
- **Environment, not mocks.** Tests fake the environment (network, clock, storage servers),
  never the program under test. No Docker: dependencies are child processes started by
  `tests/e2e`, in their own process group and killed with the test.

## Before a pull request

```sh
nix develop -c cargo fmt --all --check
nix develop -c cargo clippy --workspace --all-targets --locked -- -D warnings
nix develop -c cargo test --workspace --locked
nix develop -c scripts/check-server-deps.sh
```

A change under `desktop/` (or to the client library it uses) also runs:

```sh
nix develop -c cargo fmt --manifest-path desktop/Cargo.toml --all --check
nix develop -c cargo clippy --manifest-path desktop/Cargo.toml --all-targets --locked -- -D warnings
nix develop -c cargo test --manifest-path desktop/Cargo.toml --locked
nix develop -c desktop/scripts/previews.sh   # and look at the PNGs a visible change touches
```

A change under `web/` (the dashboard, see `docs/dashboard.md`) follows `web/STYLE.md` and also runs:

```sh
cd web
nix develop -c pnpm install --frozen-lockfile
nix develop -c pnpm wasm   # builds crates/oxabl-cache-web-crypto into src/wasm/
nix develop -c pnpm fmt:check
nix develop -c pnpm lint
nix develop -c pnpm typecheck
nix develop -c pnpm build
nix develop -c pnpm check:csp
nix develop -c pnpm test   # Playwright, in the Chromium of the nix shell
```

A change under `app/` (the web app, see `app/README.md`) runs the steps of the `app` job in `.github/workflows/ci.yml`, in `app/`:

```sh
cd app
nix develop -c pnpm install --frozen-lockfile
nix develop -c pnpm run wasm
nix develop -c pnpm run check
nix develop -c pnpm run types:check
nix develop -c pnpm run build
nix develop -c pnpm run check:csp
nix develop -c cargo fmt --check
nix develop -c cargo clippy --all-targets --locked -- -D warnings
nix develop -c cargo test --locked
nix develop -c pnpm run test:scripts
nix develop -c pnpm run check:fixtures   # the recordings against a real server, by shape
nix develop -c pnpm run test:full-stack  # the app's client against a real server
nix develop -c pnpm run test:browser     # Playwright, in the Chromium of the nix shell
```

The last three need unprivileged user namespaces. A change to a route or a field of the server's `/v1` API that the app reads fails `check:fixtures`: run `app/scripts/record-server-fixtures.sh`, adapt the app and commit the new recordings. `app/tests/browser/world` is a member of the root workspace, so it shares the root `Cargo.lock`.

A change to `crates/oxabl-cache-crypto` or `crates/oxabl-cache-web-crypto` also checks the WebAssembly build:

```sh
nix develop -c cargo clippy -p oxabl-cache-web-crypto --target wasm32-unknown-unknown --locked -- -D warnings
```

`pnpm check` runs all of them in this order. `pnpm fmt` writes the formatting. A visible change to the dashboard follows the design laws in [docs/dashboard.md](docs/dashboard.md#look): look at the page in light and dark, at 1280 px and 390 px wide.
