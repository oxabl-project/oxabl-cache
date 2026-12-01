# oxabl-cache app

The web application for the hosted oxabl-cache service, on [Laravel for Rust](https://laravel.com/rust/docs) with an Inertia, React and [ui-sdk](https://ui-sdk.dev) frontend. It is an evaluation slice for now:

- `GET /v1/me` of [the protocol](../docs/protocol.md), with the bearer token checked by `oxabl-cache-core` and errors in the protocol's envelope (no `request_id` yet).
- `/caches`: one Inertia page that signs a member in with a cache token, kept in the session, and lists the caches it can see with their quota.

The use cases come from `oxabl-cache-core` by path. Its metadata stays in its own SQLite file (`OXABL_META_PATH`, default `storage/app/meta.sqlite`), apart from the app's database. Compaction is not wired: it stays in `oxabl-cache-server`.

It is its own Cargo workspace and its own pnpm project, as `desktop/` and `web/` are, so the framework's dependency tree stays out of the server's lockfile and its dependency gate.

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
