# Plan: the next addition to `.oxabl/cache.toml`

Status: proposal. Nothing here is implemented; the client's behaviour for today's keys does not change.

## The problem

`Config::from_repo` (`crates/oxabl-cache-client/src/config/repo_file.rs`) reads a fixed set of keys and refuses any other key with `ConfigError::UnknownKey`. That is right for trust pins: a client that ignored a pin it does not know would trust less than the file says, and nobody would see it.

The cost showed with `[login]`. Releases before 0.4.0 refuse a file with the table, so one commit of the file turns the remote cache off for every developer and CI job with an older client. `oxabl` embeds the client and goes on without the cache, with exit code 0: the build compiles everything and stores nothing. The docs and the app's cache page now say that `[login]` needs client 0.4.0 or later, and the page offers the file without the table. `[login]` stays strict: its issuer is close to a pin, because it must never come from the server.

This plan is the rule for the key after `[login]`, so that the next optional addition does not turn the cache off for a client that is one version behind.

## What stays the same in both options

- **A trust pin always goes in `cache.toml`, strict.** A pin is a value that, if a client ignored it, would weaken a check: `tenant`, `cache`, `owner_keys`, `min_roster_version`, and the `[login]` issuer and client ids. A new pin raises the minimum client. It ships with the minimum version in the app's panel, in `docs/client.md` and in `cache-toml`'s note, and the panel offers the file without it while older clients are common. An old client that fails closed on a new pin is correct; it must only be told why (see "Open points").
- **A compatibility test.** The test the issue asks for reads the files that the app, `cache-toml` and `Invite::cache_toml()` write with the oldest client the project supports, and records the result. A new addition then shows its cost in a failing test, not in a slow CI pipeline.

## Option A: one table whose unknown keys a client ignores

The top level and `[login]` stay strict. A new table, for example `[settings]`, holds data that is not a pin, and a client ignores the keys of that table that it does not know.

- **A client one version behind.** It must already know the table. Releases 0.4.0 and 0.5.0 do not, so they refuse a file with `[settings]` exactly as 0.3.0 refuses `[login]`. The rule therefore costs one more round of this issue: release a client that knows the empty table, wait until `oxabl` and CI images have it, and only then write keys into it. After that round, each new key in the table is free for clients one or more versions behind.
- **Trust pins.** The table is the one place where a key can be ignored, so a review rule must keep every pin out of it. A pin put there by mistake is silently ignored by every older client, which is the downgrade the strict reader exists to prevent. A typo in a key in the table is also silently ignored.
- **Files the app writes.** One file, as today. The app, `cache-toml` and invites write the new key as soon as the server knows it; older clients ignore it.

## Option B: a second file that old clients never read

Data that is not a pin goes in its own file next to `cache.toml`, for example `.oxabl/<topic>.toml`. A client that does not know the file never opens it.

- **A client one version behind.** It reads `cache.toml` as before and keeps the remote cache on. This works with every client released today, with no release first. The feature that needs the new file is missing in the old client, and nothing else is.
- **Trust pins.** `cache.toml` stays the only file with pins, and every key in it stays strict. The new file can be strict too, so a typo is an error, not a silent no-op. One rule is needed in the client: an error in the second file fails only the feature that reads it, never the remote cache. The second file goes through the same checks as `cache.toml` (a regular file inside the repository root, no symlink out).
- **Files the app writes.** The panel shows two files when the tenant uses the feature, and each has its own copy button. The guides, `cache-toml` (a flag or a second command) and invites (`Invite::cache_toml()` and a sibling) name both files. A person who commits only `cache.toml` gets a working cache without the feature.

## Comparison

| | A: ignored table | B: second file |
| --- | --- | --- |
| Clients released today (0.4.0, 0.5.0) | refuse the file until a client that knows the table is everywhere | keep the cache on |
| Every later addition | free for older clients that know the table | free for every client |
| A pin put in the wrong place | silently ignored by older clients | stays in `cache.toml`, strict |
| A typo in a new key | silently ignored | an error in that feature only |
| What the app and the CLI write | one file | one or two files |

## Recommendation

Option B. It is the only option that helps clients already released, and it keeps every key strict, so the trust model has no ignored keys at all. Its cost is in the onboarding text and the app's panel, which can show a second file only when the tenant uses the feature that needs it.

## Open points

- **The unknown-key message.** The issue's step 4 asks the message to say that the file may need a newer client ("unknown key `x`: the file may need a newer client"). It is independent of the choice above and is not done here.
- **Which data goes where.** The person who adds the next key decides if it is a pin. When unsure, it is a pin.
