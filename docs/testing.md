# Testing

There are no unit tests. Every test drives the product as a consumer would: the
`oxabl-cache-server` and `oxabl-cache` binaries, raw HTTP, and the public API of
`oxabl-cache-client`. Tests assert outcomes (bytes on disk, HTTP statuses, usage
figures), never internal state. Fuzzing covers the parsers and the install path.

## Harness

`tests/e2e` is a separate package (`oxabl-cache-e2e`). Its only workspace dependency is
`oxabl-cache-client`, used through its public API. Its frame parser for `OXLR`, `OXCM`
and the other frames is written independently from protocol.md. The hostile proxy
and the storage attacks below use it, so it also checks the spec.

- **Server under test.** The harness builds `oxabl-cache-server` once
  (`cargo build -p oxabl-cache-server --locked`) and starts it per test with a generated
  config: `listen = 127.0.0.1:0`, a GC interval of 200 ms, timers a loaded machine
  cannot outrun (lease 60 s, URL lifetime 30 s, grace 35 s), and a fresh data
  directory under `target/e2e-tmp/<test>-<pid>/`. It reads the bound address from the
  server's `{"ready": …}` stdout line. The timers are plain configuration; the server
  has no test hooks. A test that waits for an expiry shortens that one timer and
  waits on the event (the object gone, the row gone), never on a sleep. Even
  a shortened timer stays above the seconds a request can stall under load (the
  lease-expiry tests use 12 s).
- **Backends and targets.** Each scenario file is written once and included by
  `#[path]` into one test target per backend; a `BACKEND` constant selects the
  backend.

  | Target | Store | Metadata | Notes |
  | --- | --- | --- | --- |
  | `single_node` | fs | SQLite | |
  | `single_node_postgres` | fs | Postgres | |
  | `s3_garage` | Garage | SQLite | |
  | `s3_garage_postgres` | Garage | Postgres | plus the multi-node scenarios |
  | `s3_versitygw` | versitygw | SQLite | |
  | `oidc`, `oidc_postgres` | fs | SQLite, Postgres | the OIDC suite |

  Each Postgres target has a guard test that fails when a module of its SQLite
  target is missing. `single_node_postgres` also reads `schema_migrations` from the
  database in the server's configuration, so a target that quietly ran on SQLite
  goes red. The core `behaviour` suite (crate `tests/core-behaviour`, so core has no
  dev-dependency on its adapters) picks its database from
  `OXABL_CACHE_TEST_BACKEND` (`sqlite` by default, or `postgres`).
  `oxabl-cache-meta-postgres` has its own port-level tests:
  - a scope matrix of which scopes overlap and which serialise, with a
    deterministic rendezvous so "overlap" cannot pass by luck;
  - nodes migrating at once, and a newer schema refused;
  - TLS required;
  - constraint errors, and refusal of a swallowed failed statement;
  - leader election and failover.
- **Multi-node scenarios** (`s3_garage_postgres`):
  - Two nodes commit the same keys at the same instant. Every pack is won whole by
    exactly one node, and both nodes serve the winner.
  - Exactly one node is the GC leader. When it is `SIGKILL`ed, the other takes over
    and sweeps.
  - After the 10 s refresh, each node admits about half of a tenant's burst.
  - The Postgres cluster is killed mid-commit and restarted. The commit gets 503,
    no partial rows remain, and the retry commits everything without a server
    restart.
  - **GC fencing.** Leader A runs behind the fault proxy with slowed replies and is
    caught inside a GC pass, then `SIGSTOP`ped. Its lock session is terminated, and
    rival B takes over. B is configured never to delete anything in the test window.
    The test waits until the pack's lease has run out, then resumes A. A stops
    leading, and the expired pack A would have swept is still in `packs` and in the
    bucket. A in flight with more steps to run is refused by the fence; A at the end
    of its pass gives up at its next election poll. Both leave the pack untouched.
    The session termination is limited to the test's own database, because the
    Postgres cluster is shared with the other tests of the binary.
  - **Readiness.** `/readyz` answers 503 while Postgres is stopped and 200 after it
    restarts, while `/livez` and `/v1/health` stay up. With the local-disk store,
    removing the store root under a running server makes `/readyz` answer 503 naming
    the store, and recreating it brings 200 back.
  - **Postgres timeouts.** With `statement_timeout = "1s"`, a request blocked on a
    table lock answers 503 well before the lock is released. With
    `idle_in_transaction_timeout = "1s"` and a delayed reply, the session is ended and
    the request answers 503. The server recovers in both cases.
- **S3: Garage** (nixpkgs `garage`, 1.3.1) is the primary store, run as a child
  process from the repo's devshell (`nix develop`). There is one single-node
  instance per test binary, with each test on its own bucket and random ports.
  **versitygw** (nixpkgs `versitygw`, POSIX backend) is the second, independent
  implementation. The full S3 suite runs against both on every pull request, so the
  portable subset never drifts toward one server's behaviour. Optional capabilities
  differ per server, and `s3_suite/capabilities.rs` pins them, so an upgrade that
  changes one fails and says so:

  | Server | `If-None-Match: *` on PUT | `x-amz-checksum-sha256` |
  | --- | --- | --- |
  | Garage 1.3.1 | no (a second PUT overwrites) | yes (a wrong digest is refused) |
  | versitygw (POSIX) | yes (412) | yes |

  A capability's scenarios run where the server has it, and are skipped with a
  logged reason where it does not. On Garage, a stale PUT overwrites a committed
  pack. The commit retry then gets `pack_changed`, a scrub removes the entry, and
  nothing is served. The two servers already caught one drift: versitygw answers
  `DeleteObjects` without the XML namespace, so the adapter parses that answer with
  its own namespace-tolerant parser. That parser still fails closed on anything that
  is not a `DeleteResult`. MinIO is not used: nixpkgs marks it
  insecure. The real R2 bucket is exercised by the prototype, outside this suite.
- **Postgres 18** (nixpkgs `postgresql`): `initdb` and `postgres -k <dir> -p <port>`
  from the same devshell, one cluster per test binary, one database per test.
- **Fault proxy.** A small TCP proxy that the harness puts in front of Postgres or
  the store can delay, cut or drop a chosen reply. It fakes the network, never the
  program under test.
- **Fake clock.** Day-boundary tests run the server under `libfaketime` (from the
  devshell) with an accelerated clock. Rate-limit tests run it under a **frozen**
  clock set to the present instant, so the token bucket cannot refill during the
  test and S3 signatures stay inside the store's skew window. This fakes the
  environment's time; the server has no clock hook.
- **No Docker.** Every dependency is a child process in its own process group, with
  `PR_SET_PDEATHSIG`, killed on drop. The drop returns only once the whole group has
  exited, so a restart on the same data directory cannot meet a dying member. A cluster
  that loses the race for its port to another process starts again on a new one. The
  harness never lists, stops or creates containers, so it cannot touch anyone else's.
- **Fixtures.** A generator makes synthetic artifact sets that look like r-code (a
  binary header, a string table, sizes log-uniform from 4 KB to 7 MB). Every file and
  path embeds a unique random canary. No Progress runtime is needed.
- **Golden files.** `crates/oxabl-cache-crypto/tests/behaviour/golden.rs` opens files that an earlier release wrote: a signed roster with its age keyring, a passphrase-protected identity file, an owner vault (its scrypt stanza is compared with a fresh vault's) and ES256 and RS256 sign-in tokens signed by OpenSSL. They guard the wire formats against a cryptography dependency upgrade. `examples/write_golden.rs` writes the first three from fixed identities; run it on the release to compare against, not on the code under test. The pure Rust token check of the browser build compiles out whenever `seal` is on, so `crates/oxabl-cache-crypto/tests/portable_tokens.rs` checks the same tokens, and a 2047-bit RSA key, in its own run: `scripts/check-portable-verify.sh` (CI job `dependency-gate`).
- **Terminals.** `session::without_terminal` starts a child in a session with no
  controlling terminal, so a prompt on `/dev/tty` fails instead of waiting for whoever
  runs the tests. `session::Terminal` gives a child a pseudo-terminal of its own as its
  controlling terminal, and the test types at its prompts and reads what the terminal
  showed, echo included.
- **Driver.** `oxabl-cache-e2e-driver` is a small binary over the public client API. It
  prints one progress line per phase, so the harness can `SIGKILL` it at an exact
  point.
- **Fake IdP.** A test tool that serves discovery and JWKS and mints ID tokens
  shaped like those of GitHub Actions and GitLab CI. It also serves a GitHub-style
  token request endpoint that records the audience each client asks for. It can sign
  RS256, ES256 and EdDSA, rotate keys, redirect discovery, and pad or stall the key
  set. It can also serve the device authorization grant (`idp::device`): a device
  endpoint and a token endpoint that answer `authorization_pending` and `slow_down`
  before approving, deny, or mint tokens for a chosen audience and subject. The device endpoint
  requires PKCE S256, and the token endpoint refuses a verifier that does not match the challenge. An issuer with a list of clients (`idp::clients`) serves both grants for each, and can mint as Zitadel does: `aud` lists every client and a project id, and `azp` names the client the token is for. The OIDC tests (target `tests/e2e/tests/oidc`) run the server, the fake IdP
  and a fake DNS server, whose answers change at run time or alternate per query,
  inside an unprivileged user and network namespace. Each test enters its own
  namespace (`netns::enter`). The launcher configures the namespace as root, then
  runs the test as the invoking uid (`unshare --user --map-user`, with
  `ip_unprivileged_port_start=0` so the IdP can bind 443), because Postgres refuses
  to run as root. The test inside the namespace gets no proxy variables
  (`HTTPS_PROXY`, `ALL_PROXY` and the others): a proxy outside the namespace cannot
  be reached from inside it, so the command line would fail every request to the
  IdP. Ubuntu 24.04 runners restrict unprivileged user namespaces
  through AppArmor, so CI lifts that restriction before the tests. The IdP
  listens at `10.99.0.10:443`, the only allowed range, with a
  test CA the server trusts. **Decoy listeners** sit on every address that must stay
  unreachable: `127.0.0.1`, `::1`, `10.0.0.5`, `172.16.0.1`, `192.168.1.1`,
  `100.64.0.1` and `169.254.169.254`. A refusal is therefore proven by "no
  connection reached the decoy", not by "connect failed".
- **Fake event receiver.** `receiver::Receiver` serves HTTPS with a certificate of the
  test CA on its own thread, records every request of the server's event sink with the
  status it answered, and answers 200, a chosen status or a redirect, scripted per
  request. `Delivery::signed_by` checks the signature as protocol.md documents it. The
  event tests (`single_node` `events`, on both stores, and `oidc` `events`) run it in a
  network namespace at `10.99.0.20:443`, which `[notify] allowed_private_ranges` lets the
  server reach; a second listener at `10.99.0.21`, never allowed, proves that a redirect
  is not followed and that a name resolving to a private address is not called. It can
  also hold a request before it answers (`Reply::Stall`), and records when each request
  arrived. The webhook tests (`oidc` `webhooks`, on both stores) run receivers at
  `10.99.0.20` and `10.99.0.22`, which `[webhooks] allowed_private_ranges` lets the
  server reach, with a fake DNS server of their own and a libfaketime clock file;
  `CacheServer::restart` kills the server and starts it again on the same database.
- **Secret Service.** `secret_service::SecretService` starts a private D-Bus session bus on
  an abstract socket and an unlocked `gnome-keyring-daemon` on it (both from the devshell),
  so a child given its environment stores and reads a passphrase without prompting and
  without touching the developer's keyring. Every other command-line test runs with
  `DBUS_SESSION_BUS_ADDRESS=disabled:`, so no test reaches the developer's session.
- **Break it once.** Every scenario and adversarial test below is first run against a
  deliberately broken server or client build (the protecting check removed) and must
  fail, naming its assertion. The break is recorded in the pull request that adds the
  test.

## Scenarios

Each test names the behaviour it protects.

| Area | Scenario and assertion |
| --- | --- |
| Round trip | CI stores 500 sets; a developer fetches them. Installed files are byte-identical, `Provenance` names the `ci` signer and `Tier::Trusted`, and no temp files remain. Repeated with `Durability::PerFile` and `Durability::Caller`. |
| Streaming fetch | Outcomes arrive per key before the whole fetch completes. A store throttled to 1 MB/s keeps the fetch alive past 30 s, because bytes flow. A store that stalls makes every pending key `Timeout` after the idle timeout, and sets already installed stay installed. |
| Output layout | Outputs live in a non-default layout (`rcode/…` for r-code, `reports/xref/…` for XREF), and `ArtifactFileRef.disk_path` points there while `path` stays `r/…` and `xref/…`. CI stores them and a developer fetches 1,000 keys in one `fetch` call: every set installs under `stage/<artifact path>`, byte-identical. A relative `disk_path`, or one whose final component is a symlink, reports `Failed(Unreadable)`. A `disk_path` under a symlinked intermediate directory stores normally. |
| Lazy store | 2,000 sets of 5 MB each are fed through `put` while the driver runs under a 512 MiB `RLIMIT_AS`, with no failure. A file rewritten after `put`, with the same size and different bytes and with a different size, reports `Changed`, and a fetch of that key afterwards is `NotFound` (nothing was uploaded). A file whose `ArtifactFileRef` hash is wrong from the start also reports `Changed`. A missing file reports `Failed(Unreadable)`. Duplicate or invalid paths report `Rejected`. |
| Config trust | `from_repo` fails with `TrustOverride` when any one of `OXABL_CACHE_TENANT`, `OXABL_CACHE_CACHE`, `OXABL_CACHE_OWNER_KEYS` or `OXABL_CACHE_MIN_ROSTER_VERSION` is set (each in its own case), and fails when `cache.toml` has an unknown key. `OXABL_CACHE_SERVER` is honoured. |
| Config format | A file without `format`, and one with each format up to the client's, loads. `format = 2` and `format = 9223372036854775807` are refused with `NewerFormat` and its exact message, also when the file has unknown keys, a missing key, a `client_secret` or a bad owner key, and wherever `format` stands among the top-level keys. A `format` that is not a positive integer is `Invalid`. An unknown key, at the top level or in `[login]`, names the hint to a newer client. |
| Config compatibility | Every file the app's panel (recorded under `tests/e2e/cache-toml/`, checked byte for byte by the app's tests), `cache-toml`, `init` and invites write is read by the recorded reader of the oldest supported client (0.4.0 to 0.5.0) and by today's client, and a file without `[login]` also by the reader of 0.2.0 to 0.3.0. The readers refuse what their releases refuse: `[login]` before 0.4.0, and `format` (even `format = 1`) before the format. |
| OIDC audience | The client requests a GitHub-style token, and the fake IdP records audience `oxabl-cache:<tenant>`. A hostile proxy then adds an `audience` field to every server response, and answers 401 with a different audience in the message: the next request still asks for `oxabl-cache:<tenant>`. A GitLab-style `OXABL_CACHE_ID_TOKEN` minted for `sts.amazonaws.com` gives `OpenError`, and the proxy sees no request carrying it. The server gets 401 for a valid token with any other audience. |
| First write wins | Two CI writers store different bytes for the same 1,000 keys. Per key, one gets `committed` and the other `exists`. Every reader installs exactly one writer's complete set. |
| Tiers | A developer's personal writes are invisible to CI and to other developers. A developer token gets 403 writing `trusted` over raw HTTP. A developer-signed record copied into `trusted` in the database is a miss (`Untrusted`) for CI. |
| Personal crowding | Hard quota of 4 full sets, GC interval longer than the test. 8 developer identities each try to store a full set. Each one's personal live bytes stop at or below 10% of hard (0.4 full sets), and the rest of each set reports `QuotaExceeded`; personal live bytes total about 3.2 full sets. CI's full upload (1 full set, so 4.2 > 4) then commits completely: its admission evicts personal entries synchronously, oldest first, and every CI entry installs. In a second case, a developer holds a large personal upload `pending` (not yet committed) while CI's upload arrives. CI is admitted over the hard quota by at most those pending bytes, every CI entry installs, and stored bytes stay under the 3x ceiling. |
| Quotas | Writes over the hard quota report `QuotaExceeded` and the build continues. With the grace set longer than the test, a full-rebuild workload pushes live bytes past 90%. Eviction stops at or just under 80% live, trusted entries written last still install, personal namespaces go first, and `reclaimable_bytes` reports the lag. |
| Dictionary lifecycle | CI publishes a dictionary (a pack with one `dictionary` segment and no entries), then moves the pointer. After waiting past the grace, the pack and segment are still live. CI stores 200 sets with the dictionary, and a developer fetches them. CI publishes a second dictionary. The first stays live while any entry names it. With the pointer already on the second dictionary, a developer (`read` only, a different namespace from CI) fetches the 200 entries compressed with the first: each lookup response lists the first dictionary's location, and every set installs byte-identical. After those entries are evicted and the grace passes, the first dictionary's pack is swept, and `quota.live_bytes` dropped by its length when it died. A dictionary committed without a pointer update is marked dead after the grace, and its pack is swept. |
| Live-byte accounting | A personal commit with two entries naming one artifact segment (the same `segment_idx`) gets `invalid` for both, and nothing is credited. Throughout every quota, GC, compaction and dictionary scenario, the harness reads `quota.live_bytes` after each step and compares it with the sum of the lengths of live segments, computed from the database by the attacker-side SQL reader. They are always equal, and never negative. |
| Losing packs | Two CI writers store different bytes for the same 500 keys, one after the other. Every entry of the second pack is `exists`. After the grace, the second pack's object is gone from the store and `stored_bytes` is back to one pack's worth. |
| Retention and GC | An entry idle past retention disappears and its pack is deleted after the grace. An entry that is never read retires on time too (it has an access row from commit). A reader holding a URL issued before eviction still downloads within the grace. |
| Compaction | A churn-heavy workload leaves packs under 50% live. After compaction every live entry still installs correctly and stored bytes drop. |
| Rotation | After `member remove`, the removed identity cannot open new-epoch records. Clients pinned to the new `min_roster_version` refuse the old roster. |
| Sample route | `GET .../sample` on every metadata backend: an empty cache gives an empty sample; a sample holds distinct live trusted ids only (never a personal entry), asking for more than the cache holds returns all of it, and ten samples are not all the same ids; `n` of 0, 1,001, negative, non-numeric or missing, and a namespace other than `trusted`, are 400; no credential is 401 and another tenant's cache is 404. |
| Member command line, lifecycle | `crates/oxabl-cache-cli/tests/member`. An owner runs `identity new`, the tenant administrator (through `oxabl-cache-admin` and the tenant API) creates the cache with the printed owner key, and `init` publishes roster v1. A `ci` identity (`identity new --secret-out`) and a developer join with `member add`; the client library, as oxabl uses it, stores and fetches with each, and the developer's personal entry reads back as `personal`. `member remove` starts epoch 2: the removed identity gets `IdentityNotInRoster`, its old handle misses every epoch-2 entry, and the command prints the new `min_roster_version`. `rotate` leaves the old epoch readable, `rotate --purge` leaves nothing readable under it (every fetch and probe from a handle opened before the rotation misses), and a fresh handle stores and fetches again. |
| Member command line, owners | `owner add` publishes a roster signed by both owners: a checkout pinned only to the old key and one pinned only to the new key both open it. `owner remove` by key starts a new epoch signed by the remaining owner: a checkout pinned only to the removed key gets a roster error, one pinned to the remaining key opens, and the removed owner can no longer change the roster. A descriptor that does not match the cosigning identity, a missing cosigner, removing the signing owner, an unknown owner and `member remove` of an owner each fail and leave roster version and epoch unchanged. |
| Member command line, dictionary | `dict train --publish` as a `ci` member reports a gain of at least 1.3x on held-out files and moves the pointer to version 1; the next 40 sets upload at under 80% of the bytes the same sets took before, and a developer fetches all of them byte-identical. Noise outputs (gain under 1.3x), a developer's `--publish` and too few files publish nothing (`dictionary_version` stays 0) and exit 1. |
| Member command line, entries | `put` as `ci` commits one key and a repeat reports `existed`; `fetch` installs exactly its files as `trusted`, honours `--expect` (a wrong set is `pathmismatch`), reports `notfound`, and refuses a malformed key, a missing file or a path that escapes (exit 2). A developer's `put` lands in the personal namespace, which `ci` cannot fetch. `verify --sample n --keys` verifies exactly the sample, never more than the keys, and exits 1 with an unknown key or a personal-tier entry in it; its scratch directory is gone afterwards. |
| Member command line, sampled verification | `verify --sample n` without a key file verifies `n` entries the server names, never a personal entry and never more than the cache holds; once the signer is removed from the roster every sampled entry is a miss and the exit is 1; an empty cache exits 1 with "nothing was verified"; `--sample` outside 1 to 1,000 is exit 2. |
| Member command line, failure log | An unreachable server makes `status` exit 1 with `on: false`, and the failed `open` is the first entry of `recent_errors` (text and JSON, newest first, with a UTC time that matches the logged one); a working cache shows none. The log file has mode 0600 in a directory of mode 0700. A fetch the library could not verify logs one line with the count, which `status` shows from another process; an entry that is merely absent logs nothing. After a refused token in the environment and a store whose file vanished, the log holds neither a token, a passphrase, a file or workspace path nor the file's content. A seeded log of 30 entries keeps the newest 30 after two more failures, one of 30 entries of 200 bytes shrinks under 4 KiB with the newest kept, and a group-readable log is private again. With a regular file where the log directory would be, a failing and a working run behave as without it; garbage lines are dropped. A writer does not write while another holds the lock and gives up after 250 ms without failing its run; once the lock is free the line lands. Twenty processes failing at once leave exactly twenty lines. |
| Member command line, login | Inside a network namespace, with the fake identity provider serving the device grant over TLS at an address the server's SSRF guard allows: `login` prints the page and code, polls through `slow_down` and `authorization_pending`, asks for `scope=openid profile email` with a PKCE S256 challenge, which the fake provider requires and checks on every poll (a new challenge for each login), and stores a mode 0600 session of about 12 hours that `init` and `status` then use. `logout` deletes it and the server answers 401 for its token. An ID token with another audience never reaches the server (the server log shows no exchange) and stores nothing, a denied login and an unknown person store nothing, and each exits 1. An issuer that refuses the connection gives exit 1 with the discovery URL and the reason. |
| Member command line, secrets | No command prints a passphrase, token or identity string, in JSON or text. `OXABL_CACHE_TOKEN` and `OXABL_CACHE_IDENTITY` are enough for a CI job to publish a dictionary and read `status`, and `OXABL_CACHE_IDENTITY_PASSPHRASE` unlocks an identity file; a file named by a flag wins over each variable and a named file that is missing is never replaced by the variable. No output, text or JSON, success or error, carries a value from the environment, and no flag takes a secret as its value (the help texts name files only, and `--token x` is an unknown argument, exit 2). A passphrase, token or identity file with group or other permission bits, and a missing passphrase source without a terminal, exit 2; a wrong passphrase exits 1. On a pseudo-terminal the passphrase is not echoed, a new identity needs it typed twice the same, and different entries make no file. Identity files are age files with mode 0600 and are never overwritten. A repository without `cache.toml` exits 2; an unreachable server exits 1 and `status` says the cache is off. |
| OIDC | A matching policy yields a session with the policy's scopes. A wrong `aud`, an expired token, `alg: none`, an HMAC algorithm, an unknown `kid` or an unmatched claim gets 401. A policy with only `environment` (no immutable id claim) is refused with 400 on a GitHub-shaped issuer, on a GitLab-shaped one, and on a generic issuer registered with `sub` as its id claim. A token from another repository with the same environment name gets 401. A workload policy granting `cache:admin` or `tenant:admin` is refused. An `aud` array signs in, proves a pair and completes a pending flow client id only when `azp` names the client id; without `azp`, with `azp` naming another application of the same project (another tenant's client id), with a single `aud` and another `azp`, or with an `aud` that is not a string or an array of strings, it gets 401 (403 for a proof). The same cases stop `login` and `join` in the CLI before anything is sent, and the owner's check rejects them. |
| Sign-in by access policy | A person whose token lists the policy's group in its `groups` array signs in with no administrator call, is registered once (labelled by `preferred_username`) and reads; out of the group, the next exchange still succeeds but carries no read, and a stranger outside every policy gets 401. A manual grant adds to the policy's and survives leaving the group; a disabled user is not admitted again by the group. A policy granting `write:trusted`, `cache:admin` or `tenant:admin`, or naming an unregistered issuer, is refused with 400; the list and the database hold no claim value. `GET /v1/auth/login-config` answers 404 until a registered sign-in issuer is set, the same 404 for an unknown tenant, and 404 again once the issuer is deleted. |
| Single-tenant mode | With `[tenancy] mode = "single"`, `init` and the start make one tenant between them, `GET /v1/auth/login-config` and the exchange need no tenant id, a person in the admin group gets `tenant:admin` and lists caches, the same person out of the group gets no administration at the next sign-in, and a stranger gets 401. The admin group grants nothing in another tenant that registered the same issuer. A multi-tenant server answers 404 for the login config and 400 for an exchange without a tenant. Bad `[tenancy]` settings stop the start. |
| Join requests | A reader's device files a request whose ID token carries the documented nonce of its descriptor; an owner token with `cache:admin` lists it with the label, the descriptor and the ID token, approves it once (a second decision is 409) and finds it under `approved`; a reader cannot list. A token without a nonce, a nonce bound to another descriptor, another person's token, a bad signature and a malformed descriptor are refused and file nothing; a new request replaces the person's pending one. |
| Approving joins | Three people sign in and file join requests; `approve --admit groups=/oxabl-readers` checks each against the pinned issuer, adds the two in the group in one roster version (2) as readers, who then open the cache, and leaves the third waiting; a second pass publishes nothing. With the `[login]` issuer pinned elsewhere it exits 2, and once the issuer rotates its key, the request whose token the old key signed is rejected and nothing joins. |
| Joining from the command line | `join` in a repository with a `[login]` table makes an identity, sends the authorization request with PKCE S256 and a nonce through a stand-in browser that follows the fake provider's redirect to the loopback callback, files the request, and the person reads as a reader after `approve`. A sign-in whose ID token carries another nonce exits 1 with the reason and files nothing. |
| Audience across the CLI | `owner vault` pins the `[login] client_id` of `cache.toml` (the default without one) in a version 2 document, a new run re-pins it and kills the earlier passphrase, and a client id that is not 1 to 256 printable characters is refused before anything is stored. Against a server with per-issuer audiences: `login` and `join` with a GUID client id (pinned, or named by `login-config` for the same issuer) are exchanged and approved; after the tenant changes its client id, `approve` stops with the re-pin message and decides nothing until the owner sets the new client id in `cache.toml` and runs `owner vault`. |
| Tenant commands | `crates/oxabl-cache-cli/tests/member`, against a server with a fake identity provider. `tenant issuer`, `sign-in`, `access-policy`, `users`, `grants` and `policies` run as the tenant administrator and as a member; the member is refused with the missing scope and changes nothing. A shared issuer is refused with the `--required-claim` hint and registered with it, and its value is never printed. `sign-in set` is refused for a token of another client id, one 11 minutes old, a used one and one without the required claim, and accepted from a file or from a device sign-in whose token has the right audience; the required claim is kept, set or cleared as the flag says, and `sign-in show` names it without its value. Clearing a shared issuer's claim gets the same hint, because the client matches the server's `reason`. The administrator works from a stored login session, an admin token file, or `--server` and `--tenant` with no repository. |
| Webhook commands | `crates/oxabl-cache-cli/tests/member`. A reader and a tenant administrator without `cache:admin` get exit 1 naming the scope, an empty stdout, no secret file and no change. `add` writes the 64-hex secret to a mode 0600 file and neither prints it to stdout nor to stderr (checked by the whole secret), refuses an existing file, and deletes the webhook again when the file cannot be written; it prints the full URL once. `list` shows the host, state, last status, failures and events, and neither the secret nor the URL's path or query. `enable` and `remove` act on the named id (404 afterwards, a malformed id is exit 2). `http://`, a private address and another port are refused with the server's message and leave no file. With `--server`, `--tenant` and `--cache` no repository is needed. |
| Required-claim refusal | `tests/e2e` `oidc` and `oidc_postgres`, `required_claim`. A shared issuer without a claim, in the three spellings, as a built-in one, by the operator's `subject` form, by clearing the claim with `PUT /v1/tenant/sign-in` and at tenant creation, is 400 with `reason: required_claim_needed`; an empty claim value is a 400 without it. `GET /v1/tenant/sign-in` names the claim, `{"claim": "hd"}` or `null`, through set, restrict and drop, and never carries its value. |
| Join requests, listed | `join-requests list` shows the pending requests oldest first with no ID token, then by state after `approve`; a reader gets exit 1 naming `cache:admin`. |
| `cache-toml` | The output equals the app's file for the same cache byte for byte (`[login]` only when the tenant has a sign-in, with the client id `login-config` names), follows the roster version, takes a public origin, and as a repository's `.oxabl/cache.toml` it makes `owner vault` pin that client id. A member gets no file. |
| Owner vault | `single_node` and `single_node_postgres`, through HTTP. A first put at version 1 and a second at 2 are stored; a repeated version 2 and a skipped version are 409 with `reason: vault_version` naming the stored version, and the newest bytes read back exactly with `Cache-Control: no-store`. A second owner of the same cache gets 404 for the first one's vault and its own versions start at 1; a reader, a trusted writer, a personal writer and the tenant administrator get 403 on all three calls; another tenant gets 404. A vault over 64 KiB, an empty one, one without the age header, bad or unpadded base64 and an unknown field are 400 and store nothing; 64 KiB exactly and the bare header are accepted. Delete gives 204 and then 404, and a put starts at 1 again. Deleting the cache removes its vault rows and keeps another cache's. |
| Tenant names | `single_node` and `single_node_postgres` `tenant_names`, through HTTP, and the core `behaviour` suite on both databases. A name over 64 characters, one that is empty, starts with punctuation, ends in a space, holds two spaces or a character outside ASCII letters, digits, space and `. , - _ & '` is 400 `bad_request` stating the rule, with and without `admin`, and creates nothing; `Acme Inc.`, `Smith & Sons, Ltd.`, `O'Brien-Lee`, `acme_ci` and a 64-character name are 201. A name that differs from a tenant's only in ASCII case is 409 `exists`. A tenant renamed in the database to a name the rule refuses still lists, reads and serves its admin and reader tokens, before and after a restart. `[tenancy] name` that the rule refuses stops `init`, and stops a start only when no tenant has that name. The admin CLI's `tenant create` exits 1 with the rule. The app's organization form runs the same table. |
| Issuer SSRF | Registering issuers at `https://127.0.0.1`, at a private address, at a name that resolves to a private address, and at a public URL that redirects to a private one: every case is refused, and no decoy listener sees a connection. With an issuer allowlist configured, an unlisted public issuer is refused. |
| DNS rebinding | The issuer's name resolves to its allowed address at registration. The fake DNS then answers with a private address for the periodic JWKS refetch, and again for a refetch on an unknown `kid`, and then alternates answers between the check and the connect. No decoy listener ever sees a connection, the refetch fails, and the IdP's own listener sees only connections whose SNI is the issuer name. |
| Roster checks | A `cache:admin` token's PUT of an unsigned roster, a roster signed by an unregistered key, or one with epoch `current + 2` gets 400, and clients keep working. A roster signed by both the old and the new owner key opens for clients pinned to either. |
| Tokens | A revoked or expired token gets 401 on the next call, mid-session included. |
| Tenancy | Tenant B's token on tenant A's cache gets 404. |
| Usage | `usage export` equals the counts the test drove (bytes, ids, hits, commits). |
| Ledger across roll-up | Two server nodes share one Postgres through the fault proxy, under an accelerated fake clock. The proxy drops the reply to one of node A's flush commits just before midnight, so node A retries after the 01:00 roll-up. Node B is `SIGSTOP`ped across the roll-up with counters in memory, then resumed. The monthly export equals the driven counts minus exactly node B's late counters (also reported by `oxabl_cache_ledger_late_dropped_total`), and nothing is counted twice. A third node restarts mid-test: its new process draws a new `node_id`, and its first flush after the restart is counted, not ignored. The fault proxy fails one of node A's flushes outright. Node A sends nothing newer until that flush succeeds, and `oxabl_cache_ledger_ignored_flushes_total` counts only replies that were dropped after the write. |
| Migration | A populated SQLite database (two tenants, three caches, tokens, usage ledger, committed packs) is migrated to Postgres with `--from a.toml --to b.toml`. The printed per-table counts and digests match the source, the source file is unchanged, and every live pack is in the target store with the source's bytes: in a second directory, in a Garage bucket, or left in place when both files name the same store. A second run is refused as "not empty", writes no pack and leaves the target as it was. The server switched to the target configuration serves every lookup (old tokens, the operator token, quotas, object bytes) and takes new writes. A pack with a flipped segment byte, a flipped footer byte, a truncated body or no object at all refuses the migration, names the pack and leaves every metadata table of the target empty, whether the packs are copied or verified in place. A source with an unknown table, a missing configuration, a SQLite target or a Postgres source is refused before the target is touched. |
| Backup | A writer commits packs continuously while `backup` runs. The copy is restored over `meta.db` and the server restarted. Every pack committed before the backup began is fully present and none is half present, the counters equal the restored packs, scrub finds nothing, and new writes work. The copy has mode 0600, no staging file is left, and a second backup to the same path is refused. |
| Deletion and teardown | Deleting a cache gives 404 at once on lookup, info, reservation, a repeated delete, and an old object URL, while its bytes and rows are still present. After the grace, its objects and rows are gone and its name is free, while a sibling cache and another tenant are unchanged and the usage ledger keeps its rows. Deleting a tenant gives 401 for its tokens at once, and empties every table for it after the grace. A server `SIGKILL`ed twice during a teardown with `gc.batch = 2` completes it after restarting. Runs on every backend. |
| Secret modes | The URL key file at 0600 and at 0440 with the server's own group starts without a warning; 0444, 0404, 0460 and 0644 warn `readable by other users`. **Not covered yet:** 0440 with a group the process is not in, which must warn. The harness cannot create a file owned by a foreign group without privileges. |
| Health | `/livez` and `/readyz` answer on the metrics listener only. `/readyz` answers 503 naming the store while the local store root is removed, and 200 again once it is back. `/v1/health` answers 204 with no body, with or without garbage credentials, and stays 204 after the tenant's burst is exhausted. |
| Operator tokens | A second token is minted, the first is revoked with it, and the first is refused at once (CLI and raw HTTP). The list shows `revoked_at`. Revoking the last valid token gets 409 `last_operator_token`. A tenant token is not an operator token. Runs on SQLite and Postgres. |
| Client durability | 300 keys fetched with `Durability::PerFile` under throttling: every `Installed` file exists complete and byte-identical when its outcome arrives. A driver `fetch` `SIGKILL`ed at a random point (4 rounds, fresh stage each) leaves only temp names, or files byte-identical to what was stored. That `syncfs` ran before the renames is not observable black-box; neither is a power cut. |
| Restore | A database snapshot older, then newer, than the bucket gives only misses, and reports clear the stale entries. |
| Cloud configuration | `single_node` and `single_node_postgres` `cloud_config` run `check-config` through the committed `deploy/cloud/server.sh` (which sets `OXABL_DB_URL` from `DATABASE_URL`, and refuses without `DATABASE_URL`) on `deploy/cloud/server.toml` with only the variables of a Cloud deploy (fake values). `db-url.sh` rewrites the us-east-2 and another region's `ep-….aws-<region>.pg.laravel.cloud` host to Neon's `<region>.aws.neon.tech` name, keeps a query string, and leaves the `aws-less` us-east-1 form and any other host unchanged; with a stub server binary, `server.sh` exports the rewritten URL and passes its arguments. With all of them it loads: `[::]:$PORT`, the public URL from the overlay, the operator API and `/metrics` on the public listener, Postgres, S3, the claim key and the event sink. Without any one of the eleven variables it is refused, and the refusal names the variable, or for an overlay the key it sets. A pooled database host, a 31-character events secret and an uppercase claim key are refused, naming their variable. No output holds a secret value, the database password or endpoint id, or the R2 account id. `deploy/cloud/smoke-local.sh` runs `deploy/cloud/smoke.sh` against a local pair, then checks that it fails on an app without `CACHE_EVENTS_SECRET` and on a server without `admin_on_public`. |
| Cloud app build | `single_node` `cloud_build` runs `deploy/cloud/wasm-std.sh` with a stub `rustc` and no network: the pinned `rust-std` version is the channel of both `rust-toolchain.toml` files; a toolchain that has `wasm32-unknown-unknown` is left alone and nothing is fetched; a `rustc` of another version is refused before any download; an archive that does not match the pinned SHA-256 is removed and nothing is installed. The download itself runs only in a Cloud build. |
| App contract | The web app (`app/`) calls `/v1` as a client, and two checks fail when it and the server disagree on a route or a field. `app/scripts/check-server-fixtures.sh` records the server's answers (`tests/e2e/tests/app_fixtures.rs`, a real server and the fake IdP in a namespace) into a scratch directory and compares them with the recordings the app's feature tests replay, by shape: each call's method, route (ids replaced), status and headers, and for a JSON body every member and its type at every depth, plus the `code` and `reason` of an error. Ids, times and tokens are ignored. A member added, dropped or retyped, or a changed status, fails naming its path. `app/scripts/full-stack.sh` runs the app's own client (`app/tests/full_stack.rs`) against a fresh real server with real ID tokens: sign-in, the member's caches, a cache and the tenant's lists, access policies, the vault, a join request decided, the roster under `If-Match`, the sign-in pair, sign-out. The pages against the same server are the Playwright suite of `app/tests/browser/`. |

## Adversarial tests

The common assertion: no file at a final path ever differs from what a trusted
producer stored, the outcome is a miss, and no temp file remains.

- **Tampered storage.** Flip one byte of a pack in the segment header, a chunk body, a
  tag, the footer and the trailer, on disk, in Garage and in versitygw. Fetch misses, the report is
  confirmed, the entry is gone, and a fresh `put` then hits.
- **Swapped records.** Swap the `record` columns of two entries in the database. Both
  keys miss.
- **Replayed records.** Copy a record to another lookup id, another cache, an older
  epoch row, and the other namespace. Every case misses.
- **Truncated upload.** A raw `PUT` with a short body is refused. A commit whose
  declared size differs from the stored size gets 409 and creates no entries.
- **Wrong key.** An identity absent from the roster gets `OpenError`. A client holding
  another cache's root key misses everything.
- **Crash between upload and commit.** `SIGKILL` the driver after its PUTs. No entry
  exists, the pending pack is swept after the lease, and the quota reservation is
  released.
- **Crash during commit.** `SIGKILL` the server during a 2,000-entry commit. After
  restart the batch is entirely present or entirely absent.
- **Concurrent writers.** 32 drivers store different bytes for the same 1,000 keys.
  Every key resolves to exactly one writer's complete set for every reader.
- **Hostile server.** A proxy between client and server (and store) flips bytes,
  swaps hits' records, replays old records, truncates ranges, serves another pack's
  bytes with 200, serves a stale or rolled-back roster, and withholds URLs. There is
  never a wrong install. A roster rollback below the high-water mark or
  `min_roster_version` gives `OpenError`.
- **Malicious producer paths.** A `ci` identity stores records with `..`, absolute
  paths, backslashes, NUL bytes, duplicate paths and over-long paths, and the stage
  contains a symlink pointing outside it. The filesystem outside the stage is
  byte-identical before and after, and every case misses.
- **Claimed segment ids.** A developer opens a trusted record (they hold the root
  key), uploads a personal pack of garbage, and commits an `OXCM` naming the trusted
  segment id at an offset in their own pack. The entry gets `invalid`, the trusted
  segment's location is unchanged, and every trusted entry still installs for CI and
  for other developers.
- **PUT after commit.** After a pack's first commit, a `client_ref` retry returns
  `committed` with no URL. A replay of the original PUT URL is refused where the store
  supports `If-None-Match`, by the store's checksum where the URL carries the pack's
  SHA-256 (Garage), and by the local route. Where a store has neither, the overwrite
  is caught instead: the next commit retry gets `pack_changed`, and scrub and
  compaction report the ETag change (covered by the tamper scenarios).
- **Commit retries.** The fault proxy drops the reply to a commit, and the client
  retries. The retry returns byte-identical `OXCA` statuses in each of three states:
  - after the commit's entries were purged and their segments died;
  - after a losing commit whose entries were all `exists`, so its pack is already
    dead;
  - after compaction moved the pack's segments.

  No retry credits `live_bytes` or revives a segment, and the client reports
  `Committed` or `Existed` exactly as the first answer said.
- **Client retry discipline.** The fault proxy records every commit body. For each
  dropped reply, the retried body is byte-identical to the first. When the proxy
  instead forges `409 pack_closed` on the retry, every key of that pack reports
  `Failed(Unavailable)`, never `Committed`, and the log names the pack id.
- **Commit by a reader.** A principal with only `read` posts commits (random bodies
  and a copy of a real `OXCM`) to pack ids taken from its lookups. Each gets 403. The
  fault proxy in front of the store sees no `HEAD` or `GET` caused by them, and no
  scrub is queued. A `write:personal` principal committing to a trusted pack, or to another
  user's pack, also gets 403.
- **Second commit to a pack.** A commit to an already-committed pack with a
  different body gets 409 `pack_closed`, and so does a client commit to a pack
  written by compaction. After the sweep, every live entry still installs.
- **Decompression bombs.** A signed record with `plain_len` above the limit, and a
  stream that expands past its declared `plain_len`. Both miss with bounded memory
  (the driver runs under a 512 MiB `RLIMIT_AS`).
- **Zero-knowledge canary.** After the full suite, scan the SQLite file and a
  `pg_dump`, every object in both stores, and all server logs for every canary, every
  plaintext path and every compile key: raw, hex, base64 and UTF-16. Nothing may
  match.
- **Log canary.** Tokens, session ids, ID tokens and URL signatures never appear in
  server logs.

## Fuzzing

`cargo-fuzz` targets. Each runs for 60 s per pull request and 30 min nightly. The
corpora live in `fuzz/corpus/`, seeded from frames the e2e suite records.
`fuzz/run.sh [seconds]` runs every target in turn. **Known gap:** it currently fails
with `Argument list too long` on 3 of the 22 targets, so those three do not run until
the script is fixed; the script exits non-zero, so the failure is visible.

| Target | Property |
| --- | --- |
| `format_*` (each of `OXLQ`, `OXLR`, `OXCM`, `OXCA`, `OXPK` footer, `OXRS`, `OXDP`) | Never panics; `decode(encode(x)) == x`; output of any successful decode re-encodes byte-identically. |
| `open_record`, `open_segment` (fixed key) | Never panics, bounded allocation, `Ok` only for inputs produced by `seal`. |
| `http_request` | Arbitrary method, path, headers and body into the in-process router on in-memory SQLite and local store: no panic, every non-2xx is a valid error envelope, no 500 for malformed input. |
| `install` | Arbitrary path lists and contents into an install under a scratch root: nothing created outside the root, no temp files left, every final file complete. |

## Load tests

`tests/load` holds `oxabl-cache-load`, built on the public client API, against
`s3 + postgres` on dedicated hardware, weekly and before each release. The 30 ms RTT
comes from `tc netem` inside a network namespace on that runner only.

| Scenario | Pass |
| --- | --- |
| 50 concurrent CI full uploads of 10,000 synthetic sets | zero errors; each ≤ 12.5 s at 1 Gbit/s |
| Modelled peak: 500 tenants' worth, 4 full-graph plan lookups (20,000 ids, so 8 probes of 10,000) per second for 10 min | p99 ≤ 300 ms; database CPU ≤ 25% of a 4-vCPU primary (8 probes × 40 ms = 0.32 cores at the pessimistic estimate, 8%) |
| Capacity ramp: 10,000-id probes, raised until p99 exceeds 1 s | Reports the measured probe cost and the probes per second at p99 = 300 ms. Must reach ≥ 80 probes/s (10x the modelled peak) on a 4-vCPU primary. If it does not, the headroom in architecture.md "Scaling" is corrected in the same change. The gate never tightens a CPU threshold beyond what the measured cost allows. |
| Cold-fetch install: one client, 10,000 sets with XREF and debug lists (~30,000 files) | reports install time for `PerFile` and for `Caller` plus one `syncfs`; within 25% of the budget |
| 200 concurrent cold fetches | per-client time within 25% of the budget (architecture.md); zero wrong installs |

## Build gates

Every pull request runs:

- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo deny check`
  (advisories, licences, bans), and `#![forbid(unsafe_code)]` in every crate.
- **Server crypto ban:** `scripts/check-server-deps` fails if
  `cargo tree -p oxabl-cache-server -e normal` contains `oxabl-cache-crypto`,
  `oxabl-cache-client` or `age`. A fixture crate that depends on `oxabl-cache-crypto` must
  make the script fail; that case runs in the same job, so the gate cannot silently
  pass.
- **Public-repo hygiene:** a grep for internal identifiers over the tree, with a
  fixture that must trip it.
- The e2e suite on both backends, and 60 s of each fuzz target.
- **Under load:** `scripts/test-under-load.sh [loops] [filter...]` runs client behaviour
  tests with the test binary and the servers it starts pinned to one CPU beside busy loops,
  as a slow, shared runner would. Work added to a request path shows up here as an expired
  lease or a timeout long before fast runners notice it. CI runs the `store::` tests beside
  two loops: that fails on a build that hashes each pack twice on the PUT-to-commit path,
  and passes on a correct one. On a CI runner the whole suite, or four loops, also fails
  tests with fixed timeouts (an idle timeout, a fetch of 1,000 keys) on a correct build.
