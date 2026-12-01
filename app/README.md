# oxabl-cache app

The web application for the hosted oxabl-cache service, on [Laravel for Rust](https://laravel.com/rust/docs) with an Inertia, React and [ui-sdk](https://ui-sdk.dev) frontend. It is a blank starter for now. It is its own Cargo workspace and its own pnpm project, as `desktop/` and `web/` are, so the framework's dependency tree stays out of the server's lockfile and its dependency gate.

Local work uses SQLite. Production and CI use Postgres.

```sh
cd app
cp .env.example .env
cargo run -- key:generate
cargo run -- migrate
pnpm install
laravel dev            # the server, a queue worker and Vite; or pnpm run dev
```

Checks, as CI runs them (the `app` job in `.github/workflows/ci.yml`):

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
pnpm run check
pnpm run build
cargo test --locked
```

[AGENTS.md](AGENTS.md) holds the conventions and the skills for agents.
