# Plan: a versioned `.oxabl/cache.toml`

Status: decided, not implemented. The client's behaviour for today's keys does not change until the implementation lands.

## The problem

`Config::from_repo` (`crates/oxabl-cache-client/src/config/repo_file.rs`) reads a fixed set of keys and refuses any other key with `ConfigError::UnknownKey`. That is right for a file that holds trust pins: a client that ignored a key it does not know could trust less than the file says, and nobody would see it.

The cost showed with `[login]`. Releases before 0.4.0 refuse a file with the table. `oxabl` up to 10.1.0 embedded such a client and went on without the remote cache, with exit code 0, so a CI pipeline compiled every unit and stored nothing. The refusal itself was correct. Two things were wrong: the consumer swallowed it, and the message (`unknown key login`) did not say that the fix is a newer client.

## Decision

**One file, every key strict, and a format version.**

- `cache.toml` gets a top-level `format` key, an integer. A file without it is format 1 (today's keys, with or without `[login]`).
- A change to the set of keys or their meaning raises the format. Each client knows the highest format it reads.
- A client that reads a file with a higher format refuses it before it looks at any other key, with a message that names the fix: `.oxabl/cache.toml has format N; this client reads format M or lower: upgrade to oxabl-cache-client X or later`. The client knows which release introduced each format, so it can name X for every format up to its own; for a higher format it names the format only.
- Within a format, an unknown key stays an error (`ConfigError::UnknownKey`), and its message adds that the file may need a newer client.
- The app's `.oxabl/cache.toml` panel, `oxabl-cache cache-toml` and `Invite::cache_toml()` write the lowest format that holds what they write, so a file never asks for a newer client than it needs.

## Rejected

- **A table whose unknown keys a client ignores.** It brings back the silent failure in a new place: a typo, or a pin put in the table by mistake, would be ignored without a word.
- **A second file for settings that are not pins.** It buys compatibility with older clients, which is not a goal before 1.0, at the cost of two files to explain, write and keep in step.

## Consumers

- The format error is a refusal like any other unreadable file: `ConfigError` gains a variant for it, and a consumer treats it as it treats an unknown key.
- `oxabl` decides what a refusal does to a build. Today (oxabl-project/oxabl#909) any refused file stops the build with exit code 2, on a developer machine too; whether a developer build should fall back to the local cache with a loud warning, and only a CI build fail, is being decided in oxabl.

## Work

1. Client: the `format` key, the highest format it reads, the format error and its message, and the unknown-key hint. Tests: a file of the client's format and of each lower format loads; a higher format is refused with the exact message and before any other key is read; an unknown key names the hint.
2. App, CLI and invites: write `format` only when it is above 1 (so today's files stay byte for byte the same), and name the minimum client from the format in the panel's note.
3. A compatibility test that reads every file the app, `cache-toml` and invites write with the oldest client the project supports, so a change that raises the format shows its cost in a failing test.
4. `docs/client.md` ("Configuration") and `docs/protocol.md` if it describes the file: the format, the rule for raising it, the error.
