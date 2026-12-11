# Security

Customers treat their ABL source as their most valuable IP. r-code embeds source
paths and string literals; XREF output describes program structure; a debug list
holds the full source text. The cache stores all of these, so it is designed so that
the operator, the server, the storage provider and anyone who steals their data
learn nothing beyond sizes and timing. The client also does not trust the server for
integrity. ADRs: [0004](adr/0004-crypto-scheme.md), [0005](adr/0005-trust-tiers.md).

## Actors and trust

| Actor | Trusted for |
| --- | --- |
| Cache owner (customer) | Everything: holds the owner signing key, manages the roster. |
| CI producer (protected-branch jobs) | Writing the trusted namespace: holds a `ci` signing key. |
| Developer | Reading trusted entries; writing their own personal namespace. |
| Reader (PR jobs, read-only tools) | Reading only. |
| App page in an owner's browser | What the owner trusts it with once they unlock their vault there (below, "The owner key in the browser"). |
| Server, operator, storage provider | **Availability only.** Neither confidentiality nor integrity. |
| Network attacker, other tenants, departed members | Nothing. |

The root of trust is the customer's repository. `.oxabl/cache.toml` is committed
there and pins the cache's owner public keys and minimum roster version. Whoever can
change that file can already change what the build compiles, so no weaker root
exists.

## What the server and storage see

| Item | Visible to server and storage | Form |
| --- | --- | --- |
| Source, paths, file names, compile inputs, branch names | **No** | never sent; paths exist only inside sealed records |
| r-code, XREF, debug lists | **No** | AES-256-GCM ciphertext inside segments |
| Compile key | **No** | only the keyed lookup id, a PRF output |
| Lookup id | yes | 32 pseudorandom bytes, stable for the life of an epoch |
| Entry record | size only | sealed, padded to a 256-byte multiple |
| Segment | id, padded length, pack location | id = BLAKE3 of ciphertext; length Padmé-padded |
| Pack grouping | yes | shows which entries one upload produced together |
| Dictionary | that one exists, its id and size | sealed segment |
| Roster | version, member labels, roles, public keys | signed; the keyring inside is age-encrypted |
| Epoch number | yes | integer |
| Tenant, cache display name, user emails, token names | yes | operator-visible account data; customers choose cache names |
| OIDC claims (repository, ref) | transiently, in memory, during exchange | never persisted or logged; trust policies store keyed hashes of the expected values |
| Times, counts, access pattern | yes | when entries are written and read, how many, by whom |
| Owner vault | its size, version and time of change, and which principal owns it | an age file sealed with a passphrase (scrypt) in the owner's browser |
| Telemetry report (how a fetch or store went) | when it arrives, its epoch and size | sealed, a fixed 96 bytes per report |

**A full leak of buckets plus database** gives: ciphertext, entry counts per cache
(about the number of compile units), Padmé size classes of each artifact set, which
entries were uploaded together, access days, and account data. It gives no source,
paths, names or r-code, and no way to test a guess about a file, because lookup ids
need the customer's key.

**The sample route.** `GET /v1/caches/{cache}/sample` gives any `read` token up to
1,000 live trusted lookup ids per call, so a token alone, without a key, can enumerate
the ids of a cache and download the ciphertext behind them (tenant egress quota and
request rate apply). That is the same ciphertext a bucket plus database leak gives and
no plaintext. The ids are not secret from the server, never logged, and the client
verifies every record it fetches by them, so a lying server cannot make `verify` pass.

**Telemetry.** After each fetch and store, the client seals a report of how it went (keys
asked for, hits, misses, failures, bytes, duration, round trip, mode) under the telemetry key
of the epoch and sends it to `POST …/telemetry`. Members read the log back and compute the
team's numbers on their own machine. The report holds no key, path, label or identity, every
report has the same length, and it is bound to its cache and epoch, so the server learns that
a member finished an operation at that moment, which its own request log already shows, and
nothing about how it went. A member can forge a report, as a member can fetch and store at
will; reports are numbers to look at, never an input to a decision. Reports sealed under an
old epoch are not readable in the new one, so a removed member's history ends with them.

**Owner vault.** The app holds an owner's key in the browser. To open it from another browser, the owner's client (`oxabl-cache owner vault`, or the app) seals it, with the sign-in issuer and the loopback client id it pins (the audience join requests must carry: the loopback flow's own client id, else the sign-in's; a vault without one, written before the pin existed, means `oxabl-cache:<tenant>`), as an age file under a passphrase (scrypt, work factor 2^18) that the server never sees, and `PUT /v1/caches/{cache}/vault` stores the bytes. Only the principal that stored a vault can read it back, and the server checks only that the bytes start with the age header. A stolen vault (a database leak, or an operator) gives an attacker the file and nothing else: the only attack is to guess the passphrase offline, one scrypt of 2^18 (256 MiB of memory) for each guess. A six-word passphrase from a 7,776-word list holds about 77 bits, which is out of reach. A shorter or chosen passphrase gives less, and the strength of the vault is the strength of the passphrase. A guess that succeeds gives the owner's key.

**Size padding.** Each segment's plaintext is padded to its Padmé length, which
leaks O(log log L) bits of the size. On 100,000 synthetic sizes, log-uniform between
4 KB and 1.4 MB, Padmé cost **1.2%** extra bytes and reduced 78,408 distinct sizes to
204 classes. Rounding up to a power of two would cost 47% and is rejected, because
bandwidth is the product's cost driver. Hiding the entry count with dummy entries is
also rejected: it would cost real storage and bandwidth to hide a number (the count
of compile units) that is no secret.

## Key hierarchy

```
CRK_e  cache root key, 32 random bytes, one per epoch e (only members hold it)
 ├─ lookup_key  = BLAKE3.derive_key("oxabl-cache v1 lookup",  CRK_e)
 ├─ segment_key = BLAKE3.derive_key("oxabl-cache v1 segment", CRK_e)
 ├─ record_key  = BLAKE3.derive_key("oxabl-cache v1 record",  CRK_e)
 └─ telemetry   = BLAKE3.derive_key("oxabl-cache v1 telemetry", CRK_e)

per object, with salt = 32 random bytes from the OS CSPRNG:
   K_enc    = BLAKE3.derive_key("oxabl-cache v1 enc",    sub_key ‖ salt)
   K_commit = BLAKE3.derive_key("oxabl-cache v1 commit", sub_key ‖ salt)
```

**Member identities.** Each member has one identity: an X25519 secret (an age
identity) to receive the root key, and an Ed25519 secret to sign entries. The public
halves are listed in the roster. An identity is a single Bech32 string
(`OXABL-CACHE-IDENTITY-1…`).

**Roster.** A versioned document listing members (`name`, `role` of `owner`, `ci`,
`developer` or `reader`, signing keys, age recipients), the current epoch, the cache
id, and the keyring: `CRK_e` encrypted with age to every member's recipient. It
carries one or more owner signatures. A client ignores every signature by an
unpinned key, and every pinned signature that fails to verify. It accepts the roster
only if at least one signature by a pinned owner key verifies.

Beyond the wire format, a valid roster has:
- at least one member;
- at least one signing key and one age recipient per member;
- unique labels, unique signing keys and unique recipients across members;
- X25519 recipients only.

The member descriptor carries 32 raw bytes of X25519 key, so age plugin recipients
cannot appear in a roster of this format version.

The server stores the roster and accepts a new version only as `current + 1`, from
`cache:admin`, with an epoch of at most `current + 1`. It also requires a valid
signature by one of the cache's owner public keys, which the tenant admin registers
when creating the cache. These checks need public keys only, so a stolen
`cache:admin` token cannot brick the cache with an unsigned roster or a huge epoch.
The server can neither read the keyring nor forge a roster.

**Distribution.**

- CI: the identity is a CI secret (`OXABL_CACHE_IDENTITY`). A `ci` identity is only
  exposed to protected-branch jobs, through environment-scoped secrets. Pull-request
  jobs get a `reader` identity or none. Fork pull requests receive no secrets on the
  supported CI systems and run without the cache.
- Developer: `oxabl-cache identity new` writes the identity to
  `~/.config/oxabl-cache/identity`. The file holds only the identity string
  encrypted with age (binary format) to a passphrase (age's scrypt recipient, work
  factor 2^18, about 1 s to unlock once per session). There is no plaintext
  identity file and no loader for one. The passphrase can live in the operating
  system's keyring (`oxabl-cache identity remember`, or the desktop app), which the
  client reads after `OXABL_CACHE_IDENTITY_PASSPHRASE`; the identity file stays
  encrypted at rest either way. CI passes the identity string in
  `OXABL_CACHE_IDENTITY` instead. The developer sends the public part to an owner,
  who runs `oxabl-cache member add`.
- An OIDC-bound unwrap is rejected. It needs a service that holds key material and
  releases it for an OIDC token; if the operator runs that service, the operator can
  unwrap, which breaks zero-knowledge. Key release tied to a customer's own KMS or
  hardware token (age plugin recipients) needs a new member-descriptor version that
  can carry plugin recipients; it is not part of format version 1.
- Argon2id is not used: age has no Argon2id stanza, and a standard, audited format
  is worth more than the choice of KDF. Argon2id at m = 256 MiB, t = 3, p = 4 took
  1.08 s on this machine, about the same unlock cost as scrypt at 2^18.

**Rotation and revocation.**

| Event | Action | Cost |
| --- | --- | --- |
| Add a member | Same epoch; roster `v+1` with `CRK_e` re-wrapped to the new recipient set. | none |
| Remove a member (departed developer) | Disable their server principal (tokens and sessions die at once). Start a new epoch: fresh `CRK_{e+1}`, wrapped to the remaining members. Bump `min_roster_version` in the repository. Optionally `purge` epochs below `e+1`. | Cold cache: the next CI full build uploads ~0.9 GB in ~10 s on top of its compile, and each developer does one cold fetch (~9 s). |
| CI key compromise | As removal, plus a new `ci` signing key. Clients reject entries signed by a key that is not in the current roster, whatever their epoch. | as above |
| Planned owner-key change | Add the new key to `owner_keys` on every live branch, and sign rosters with both the old and the new key. Drop the old key once no branch still pins it alone. | none |
| Owner key compromise | Remove the key from `owner_keys` in `.oxabl/cache.toml` (a repository commit) and from the server's owner keys, then sign a new roster without it and rotate. Branches whose committed file pins only the removed key reject every new roster and run without the cache until that file is updated there. This fails closed, and `oxabl-cache status` says why. | as above |

A removed member who kept `CRK_e` can read epoch-`e` ciphertext only by also
stealing the bucket. Purging old epochs closes that window. They never see a later
epoch.

## Lookup ids

`lookup_id = BLAKE3.keyed_hash(lookup_key, compile_key)`, 32 bytes. Because
`lookup_key` never leaves members, the server cannot compute the lookup id of a
guessed source and test for its presence (a confirmation attack). The same id is used
in every namespace. Rotation changes all ids, which is what makes a rotation cold.

## Encryption

- **AEAD: AES-256-GCM** (aws-lc-rs) with single-use keys. Every segment and record
  has its own salt, so `K_enc` is used for one object only. Nonces can then be
  deterministic counters with no reuse risk and no 2^32-message limit. On this machine
  aws-lc-rs AES-256-GCM runs at 5.1 GB/s per core against 1.7 GB/s for
  ChaCha20-Poly1305, and every supported build host (x86-64 with AES-NI, ARMv8 with
  AES) accelerates AES. XChaCha20-Poly1305 with random nonces is rejected as a
  third the speed with no added safety once keys are single-use.
- **Key commitment.** The header carries `K_commit`, and the opener compares it in
  constant time before decrypting. GCM alone is not key-committing; this stops a
  ciphertext crafted to open under two keys (two epochs, two members) from yielding
  two plaintexts.
- **Segments** use a STREAM construction with 64 KiB chunks. The nonce is a 88-bit
  big-endian chunk counter followed by a last-chunk flag byte, and the associated
  data of each chunk is `BLAKE3(segment header)`. Truncation, reordering and header
  swaps fail authentication.
- **Records** are one AEAD message. Their associated data is
  `"oxabl-cache v1 record" ‖ cache_id ‖ epoch ‖ ns_kind ‖ lookup_id`, so a record
  moved to another key, cache, epoch or namespace kind fails to open.
- **No convergent encryption.** r-code is not byte-deterministic, so equal artifacts
  under different keys almost never happen, and the same key is already deduplicated
  by first write wins. Convergent encryption would buy nothing and would reveal
  equality to the server.

## Compression before encryption

The plaintext of a segment is `zstd(level 3 by default, optional per-cache
dictionary)` over the concatenated files, then Padmé padding. Compression-oracle
attacks (CRIME and BREACH) need an attacker who injects chosen plaintext into the
victim's compression context and watches sizes over many trials. The server cannot
inject anything. Members who can write already hold the key. The dictionary is
trained only from the cache's own trusted artifacts and is itself sealed. What
remains is the compressed size, which padding coarsens. Accepted.

## Integrity without trusting the server

The plaintext of each record holds: segment id, segment length, dictionary id,
plaintext length, each file's relative path and size, the producer's signing key, the roster version at signing time, and a creation time. All of it is
signed with Ed25519 over a domain-separated transcript that also covers `cache_id`,
`epoch`, `ns_kind` and `lookup_id`. The signature sits inside the ciphertext.
Records carry no per-file hashes. The signed segment id, the AEAD and the signature
already bind every byte, and the zstd frame checksum (XXH64, nearly free) guards
against decompressor faults.

**Trust tiers.**

- `trusted` namespace: a client accepts a record only if its signer is a key of a
  member whose role is `ci` in the current roster. An `owner` key is not accepted
  there: owners sign rosters, CI signs entries.
- `personal` namespace: a client accepts a record only if its signer is a key of the
  reading member themselves, and only while that member is listed in the current
  roster. A key that is not in the roster accepts nothing.
- The server enforces the same split with scopes: a developer's token cannot write
  `trusted`, and nobody can write another user's `personal`. To poison what CI or
  another developer reads, an attacker must therefore defeat both the server's scope
  check and a signature check, with a `ci` key that developer machines never hold.

**Local copies.** The tiers protect what the client fetches. A copy that a caller
keeps on disk afterwards (oxabl's local artifact cache) is only as trusted as
every process that can write it. For that reason, each `Installed` outcome carries
its `Provenance` (tier, signer, epoch, roster version), and oxabl records it with the
local entry. That recorded origin is informational, not authenticated: a process of
the same user can rewrite it. oxabl uses its local cache only in `developer` mode,
where it trusts every process of the OS user. In `ci` and `read-only` mode it uses no
local cache, except a per-job directory that oxabl empties first.

**Malicious pull requests** run code inside CI. They never hold a `ci` key or
`write:trusted`, so they cannot write. A `reader` identity lets them decrypt cached
artifacts, but the job has already checked out the source those artifacts came from,
so nothing new leaks.

**Replay and rollback.**

- A record opens only for its own cache, epoch, namespace kind and lookup id.
  Replaying an older valid record for the same key yields an older valid output of
  the same inputs, which is correct by definition: a compile key maps to "any valid
  output of these inputs".
- A record signed by a key that the current roster no longer lists is rejected.
- A record that names a roster version above the client's current roster is
  refused (`RosterVersionAhead`), because the client cannot yet judge its signer.
  This fails closed. It is a miss, and the client refetches the roster once and
  retries that lookup (client.md, "Fetch").
- Roster rollback: the client requires `roster.version ≥ max(min_roster_version,
  local high-water mark)`. CI runners without state rely on `min_roster_version`.
- A server that withholds a newer roster can keep clients on an old epoch only until
  the repository bumps `min_roster_version`. From then on the client refuses the old
  roster and disables the cache (fail closed).

**What a malicious server can still do:** refuse service, delay, drop entries
(misses), serve older valid entries for the same key, withhold a roster (bounded as
above), and observe the metadata listed earlier. It cannot read, forge, alter, mix
tiers, or make a client install a wrong or partial file.

**Out of scope:** compile-key correctness. oxabl must hash every input that affects
the output. A wrong key yields a correctly signed but semantically wrong hit, and no
cache design can detect that.

## Transport and authentication

- **TLS 1.3 only** (rustls), HSTS on the hosted service. Self-hosted clients may pin
  a CA bundle in config.
- **Tokens:** `oxc_<id>_<secret>` with a 256-bit secret, shown once and stored as
  `SHA-256(secret)` (enough for a high-entropy secret; no password hash needed),
  compared in constant time. Each token carries scopes, a cache list and an expiry
  (default 90 days, maximum 1 year).
- **OIDC workload identity** (GitHub Actions, GitLab CI, and any issuer that
  publishes discovery and JWKS documents): the job exchanges its ID token at
  `POST /v1/auth/oidc` for an opaque session token valid for 1 hour. The server
  checks:
  - the issuer against the tenant's allowlist, and the signature with JWKS fetched
    over TLS (cached at most 1 h, refetched once on an unknown `kid`);
  - the algorithm: RS256, ES256 or EdDSA (never `none` or HMAC);
  - the token was issued to one of the audiences of its own issuer (see "Audience and
    `azp`" below). A workload token carries
    `oxabl-cache:<tenant id>`, which every issuer of the tenant accepts. The client
    derives it from the `tenant` in the committed `.oxabl/cache.toml`, never from the
    server, and refuses to send a token with any other audience. A malicious server
    therefore cannot make a client mint a token for another service. Only the
    sign-in issuer also accepts the client id of the tenant's sign-in (see "Per-issuer
    audiences" below), so a workload issuer's token minted for that client id is
    refused;
  - `exp`, `nbf` and `iat` within 60 s of skew;
  - the claim conditions of a trust policy, exact matches on claims such as
    `repository_id`, `ref` or `environment`, stored as keyed hashes.
- **Every workload policy pins an immutable id**, whatever the issuer. One issuer can
  serve many repositories (github.com, gitlab.com, GitHub Enterprise, GHES, a
  self-hosted GitLab), and names can be re-registered after a rename. Registering an
  issuer names its immutable id claims, and every policy must include an exact match
  on at least one of them:
  - GitHub-shaped tokens: `repository_id`, or `repository_owner_id` plus
    `repository`;
  - GitLab-shaped tokens: `project_id`, or `namespace_id` plus `project_path`;
  - any other issuer: the claims its admin declares at registration (at least one).

  A typical writer policy is `repository_id = 123456789` with `ref =
  refs/heads/main` and `environment = cache-writer`.
- **Workloads never get administration scopes.** A policy may grant `read`,
  `write:personal` or `write:trusted` only. `cache:admin` and `tenant:admin` belong to
  humans and to tokens a human creates.
- **Issuer fetches are SSRF-guarded**, on every discovery and JWKS fetch:
  registration, each periodic refetch and each refetch on an unknown `kid`. The rules
  below live in one crate, `oxabl-cache-egress`, which the event sink and customer
  webhooks use too.
  - URLs must be `https` on port 443, with no credentials in the URL.
  - The server resolves the name itself, through the system resolver or the
    configured `dns_servers` over UDP (truncated answers are refused). It checks
    every returned address, and one forbidden address refuses the whole name.
    Forbidden ranges:
    - IPv4: `0.0.0.0/8`, `10.0.0.0/8`, `100.64.0.0/10`, `127.0.0.0/8`,
      `169.254.0.0/16` (which includes the cloud metadata address),
      `172.16.0.0/12`, `192.0.0.0/24`, `192.0.2.0/24`, `192.88.99.0/24`,
      `192.168.0.0/16`, `198.18.0.0/15`, `198.51.100.0/24`, `203.0.113.0/24`,
      `224.0.0.0/4` and `240.0.0.0/4`;
    - IPv6: `::`, `::1`, `100::/64`, `2001::/23` (Teredo included),
      `2001:db8::/32`, `fc00::/7`, `fe80::/10`, `fec0::/10`, `ff00::/8`,
      `5f00::/16`. Mapped IPv4 addresses are checked as IPv4, and NAT64 or 6to4
      addresses that embed a forbidden IPv4 address are forbidden.

    `[oidc] allowed_private_ranges` (CIDR blocks or single addresses) overrides
    this, for a self-hosted IdP on an internal network.
  - It then connects to the address it checked, with SNI and `Host` set to the issuer
    name (an IP SNI for IP literals). DNS rebinding between the check and the
    connect, or between fetches, therefore cannot redirect it.
  - At most 3 redirects, each re-parsed and re-checked from scratch.
  - Bodies are capped at 256 KiB. One 5 s budget covers the whole fetch, redirects
    included. No `Accept-Encoding` is sent.
  - Every failure shows the tenant one generic message ("the issuer could not be
    verified"), and the exchange route answers the same 401 for every token
    failure.

  An operator may also set an allowlist of issuers (`[oidc] issuer_allowlist`). The
  hosted service leaves it empty, because tenants bring their own IdP: the guard above
  and each tenant's own registration bound the issuers, and a shared issuer needs a
  required claim (below).
- **Gitea Actions** uses a scoped API token held as a CI secret.
- **Humans:** `oxabl-cache login` runs the OAuth device authorization grant
  (RFC 8628) against the tenant's IdP (or the hosted service's IdP) and exchanges the
  ID token at the same endpoint for a 12-hour session. A stored session records the
  server and the tenant it was opened for, and the client sends its token to no other
  server: a session of another server is no session. In a repository, the committed
  `.oxabl/cache.toml` names the server, the tenant and the issuer, and a `--server` or
  `--tenant` that differs from it is refused. With no repository (a tenant administrator
  before the first cache), the person names `--server` (or `OXABL_CACHE_SERVER`) and
  `--tenant`, and the issuer comes from that server's `login-config` unless `--issuer` names
  it. The server address is then the root of trust, as the committed file is in a
  repository. The ID token goes to that server, and its operator can present it to any
  cache server that trusts the issuer and the client id, the real one included: the
  ordinary exchange has no nonce or single-use check. The audience check does not help,
  because a lookalike server can name the tenant's real issuer and real device client id,
  which the real server's `login-config` gives to anyone, and `--issuer` and `--client-id`
  do not help either. `login` therefore names, on stderr and before the sign-in, the server
  that receives the token, the issuer, and where each came from (`--server` or
  `OXABL_CACHE_SERVER`; `--issuer` or the server's `login-config`), so the person can check
  the address before approving the code.
- **Access policies** let the IdP decide who signs in: a person whose token carries a
  claim value (such as a group) is registered at first sign-in and gets `read`, or
  `write:personal`, on the policy's caches. A policy never grants `write:trusted` or an
  administration scope, its value is stored only as a keyed hash, and its grants are
  worked out again at every exchange, so removing someone from the group in the IdP
  removes the access at their next sign-in. Server access is not the same as key
  access: a person admitted this way still needs an owner to add their device to the
  roster before they can read anything.
- **Per-issuer audiences.** Most IdPs generate the client id of an application (Entra ID a GUID, Okta and Auth0 a random string), so a person's sign-in token carries that client id, not `oxabl-cache:<tenant id>`. The tenant names it with `PUT /v1/tenant/sign-in`, and the sign-in issuer then accepts it besides the default. Three rules keep one tenant from receiving another tenant's sign-ins. One tenant holds an (issuer, audience) pair at a time, across the whole server: a unique index in the metadata database holds it, with every default audience stored too, and a race of two tenants for one pair leaves one. The `oxabl-cache:` prefix belongs to each tenant's own default. A released pair (a cleared or changed sign-in, a removed issuer, a deleted tenant) stays reserved for 14 days, the longest age of a sign-in an owner's client accepts, so a token minted for the old holder expires before another tenant can accept it; only the tenant that released it may take it back in that time. Setting or changing the pair needs a fresh ID token for it: signed by the issuer, issued to the client id (next item), at most 10 minutes old, and used once (the server keeps the token's `jti`, or its hash, until it is too old to pass). A tenant therefore cannot claim a client id it cannot sign in with. The Entra ID `common` and `organizations` issuers are refused at registration: their discovery `issuer` is a template, and an issuer that names no Entra tenant would accept no token or, with a looser check, every Entra tenant's.
- **Audience and `azp`.** The server, the CLI and the owner's client decide whom an ID token was issued to by one rule (OpenID Connect Core 1.0, section 3.1.3.7, items 3 to 5), in one function of `oxabl-cache-format`, the only crate both sides link. `aud` is a string or an array of strings; anything else is refused. The expected client id must be a member of `aud`: for the server, one of the accepted audiences of the token's issuer; for the CLI, the client id of the flow, or `oxabl-cache:<tenant>` or a client id the repository pins; for the owner's client, the loopback client id it pins. When `aud` has more than one member, `azp` must be present. When `azp` is present, whatever `aud` holds, it is the client id: it must be a member of `aud` and be accepted, and when several members of `aud` are accepted, `azp` decides which one. A single `aud` without `azp` works as before, which is the shape workload issuers such as GitHub Actions mint. The other members of `aud` are not checked against a trusted list: with `azp` equal to the client id, the issuer issued the token to that client, and the other members only name other parties the issuer lets accept it. Zitadel needs this: it puts the client id of every application of a project, and the project id, in `aud`, and the client the token is for in `azp`. The `azp` rule is what keeps that safe. A token minted for another application of the same project (another organization's client id, for example) also holds this tenant's client id in `aud`; without the rule, a plain "`aud` contains the client id" check would accept it, and a member of that other application could sign in here, prove a pair, complete a pending client id or file a join request an owner would approve. With the rule, its `azp` names the other application, and every check refuses it.
- **Flow client ids and secrets.** An IdP such as Auth0 or Google needs one client per kind of app, so the device flow (`login`) and the loopback flow (`join`) may each have a client id of its own besides the sign-in's client id, which the browser and every other flow use (`PUT /v1/tenant/sign-in/clients/{flow}`). Each is an (issuer, audience) pair under the rules of "Per-issuer audiences": one tenant holds it, it is reserved 14 days after its release (a change, a clear, a new sign-in issuer, a cleared sign-in, a removed issuer, a torn-down tenant, unless the other flow still uses it), and it is proven by a fresh, unused ID token for it before it is accepted. A browser cannot get a token for a device or loopback client, so an administrator may name one without a token: it is then **pending**. A pending client id holds nothing: it is no accepted audience, so no token for it opens a session, and it does not reserve the pair, so naming another organization's client id blocks nothing. It is completed only by the first sign-in with it whose token passes the proof rules and whose subject is the subject of the administrator who named it, within 24 hours. That stops a client id the administrator cannot sign in with, a token phished from another organization's member through a crafted `cache.toml` (another subject), a replayed token (10 minutes, used once), an administrator of another organization on a shared issuer (the required claim), and an IdP whose subjects differ per client, as Entra ID's do (the subject differs, the client id never becomes active, and the operator's log says why). Only a person at the sign-in issuer names a pending client id; a tenant token has no subject and must send a proof. When another tenant holds or reserved the pair at completion, the client id becomes `held`, opens no session, and the dispute route settles it. A device or loopback client may have a secret, for an installed-app client whose IdP documents the secret as not confidential (Google's TVs and Limited Input and Desktop clients). The server stores it in plain text, as it stores webhook secrets: sealing a value it hands out would protect nothing, since `GET /v1/auth/login-config` gives each flow's secret, in that flow only, to anyone who asks, because `login` and `join` run before a session exists. That is the model Google documents: an installed app ships its secret inside its program. Never store a web application client's secret, which is confidential; the server has no field for a browser secret. `GET /v1/tenant/sign-in` shows only `secret_set`; no log line, audit line, error or `Debug` output holds a secret. A wrong secret from a hostile server can only make a sign-in fail. The client takes a secret only from `login-config`, only when it names the same issuer and the same client id as the one in use, and sends it only as `client_secret` in the body of a token request to the token endpoint of the pinned issuer's discovery document, never to its device authorization endpoint; it never writes it to disk or prints it, and `.oxabl/cache.toml` refuses a `client_secret` (client.md, "Flow client ids").
- **The organization restriction of a shared issuer.** An issuer such as Google, GitLab.com, GitHub Actions or the Entra ID consumer tenant signs tokens for anyone with an account, and access policies only grant: a later broad policy (`email_verified` is `true`) would admit every account. A tenant therefore registers a shared issuer only with a required claim (`hd` for a Google Workspace domain, `tid` for an Entra tenant, an owner id for a CI issuer), and cannot remove it. The server checks it on every token of that issuer for that tenant right after the signature check and before workload policies, access policies and the user lookup: at the sign-in exchange, at join requests, at tenant creation with its first administrator, on the admins route, on `PUT /v1/tenant/sign-in` and at the redemption of an administrator invitation. A token without the value gets the same refusal as any other bad token. The value is stored only as a keyed hash, like a policy value, and the proof token of a change must carry the new value, so an administrator cannot store a value that locks the tenant out of its own sign-in. A dedicated issuer (a Keycloak realm, a single-tenant Entra ID issuer) may carry one too. The built-in list of shared issuers is extended with `[oidc] shared_issuers` (operations.md).
- **Administrator invitations.** A tenant administrator adds another administrator who has never signed in by an invitation: a 256-bit single-use secret, shown once, stored as a SHA-256 hash, valid 24 hours by default and at most 7 days, with at most 16 pending per tenant. The invitee redeems it without a session, with a fresh ID token for the tenant's current sign-in pair that carries the issuer's required claim and is used once, so a leaked invitation alone binds nobody, and a token minted for another tenant or another client id does not redeem it. The secret is compared in constant time. One transaction deletes the invitation, records the token as used and grants `tenant:admin`, so an invitation binds one person once, and a refused redemption leaves it unused. A disabled user cannot come back through an invitation. Every new administrator, by invitation or by an administrator's grant, writes an `admin_bound` audit line naming the tenant, the principal and who made it so, and raises an `admin.bound` event in the same transaction, from which the event sink's receiver can tell the tenant's other administrators.
- **Operator tokens and their scopes.** Operator tokens (`oxo_<id>_<secret>`, stored hashed like tenant tokens) reach the admin listener, and with `admin_on_public` the public listener (next item). The token `init` mints is unscoped and reaches every admin route. A scoped token reaches only the route groups its scopes name (protocol.md, "Operator administration"), and the check fails closed: a route the server does not map to a scope refuses every scoped token. A scoped token is what a service such as a hosted app holds, so what a stolen one can do is bounded on the server. It cannot create a tenant without an administrator: a scoped create must carry a fresh ID token for the new tenant's sign-in pair (the rules of "Per-issuer audiences" above), and one transaction creates the tenant, its sign-in and its first administrator, so no tenant exists that a stolen token could later claim. It cannot bind an administrator on an existing tenant (the admins route needs an unscoped token), mint a broader or unscoped token, or revoke an unscoped one. It deletes only a tenant suspended for 30 days by the server's clock, so a stolen token cannot delete a live customer's data, and a deletion started by mistake can be stopped by a resume, which restarts the hold. A stolen token can still create a tenant with an IdP of its own; that tenant attaches to no customer and holds no other tenant's pair.
- **The operator API on the public listener.** By default the admin API never leaves the admin listener, which binds loopback. A platform that publishes one port, and an app that calls the server over the internet, need it on the public listener: `[server] admin_on_public = true`. There, only scoped operator tokens pass. A request under `/admin/v1` without a valid token, or with the unscoped token from `init`, is refused before routing, so the unscoped token cannot be used from the internet even if it leaks, and a scanner learns nothing about the routes. The edge in front (Cloudflare on Laravel Cloud) ends TLS and the server has no client-certificate check, and the platform's egress addresses may change, so an address allowlist is not a boundary; the scopes and the server's own rules (above) are. One token bucket for all callers bounds the refused attempts (20, then 1 per second); while it is empty, every request under `/admin/v1` there gets 429, a valid token included, so a flood can hold off the app but not reach a route. Each refusal is counted and logged without the token, with the token's id when it authenticated. `/metrics` is served there only behind its own token of at least 32 characters, compared in constant time. The app's scoped token lives only in its environment and is rotated with `oxabl-cache-admin operator-token`.
- **Secrets in the environment.** A platform without secret files gives the server its secrets as environment variables (`*_env`, operations.md). The server reads each one at start, keeps it in a type whose `Debug` form is `[redacted]`, and names only the variable in any error. A variable may not start with `OXABL_CACHED_`, the prefix of the configuration overlay, whose type errors could echo a value. The metadata URL may then carry a password. The cost: a process's environment is readable in `/proc/<pid>/environ` by the same user and by root, and a child process inherits it (the server starts none). Files, with the permission warning, stay the default where the platform has them.
- **The event sink.** The server makes one kind of outbound call besides issuer fetches: the POST of events to `[notify] url`, a URL the operator names, never a tenant. It goes through the egress guard: `https` on port 443 without credentials, every address of the name resolved by the server and checked against the forbidden ranges above (`[notify] allowed_private_ranges` overrides them for the sink alone), the connection made to the checked address, a 10 s budget and a 64 KiB answer cap. A redirect is never followed: a 3xx answer is a failed delivery, so a receiver that redirects cannot point the server at an internal address. Each body is signed with HMAC-SHA256 over a timestamp and the raw body, with a secret of at least 32 characters from a file or the environment, so the receiver can refuse a forged or replayed request (protocol.md, "Event sink"). Events carry ids and numbers only: never a token, a secret, an ID token, an invitation, a descriptor or a name, so a leaked body or a compromised receiver learns who did what, not how to act as them. An event is written in the transaction of its change, so a refused change announces nothing.
- **Customer webhooks.** A cache administrator (`cache:admin`) may give the server a URL to post the cache's events to: the one outbound call whose target a tenant chooses. Every rule of the egress guard applies, with no override by default: the URL must be `https` on port 443 without credentials, an address literal that is private, loopback, link-local or a metadata address is refused when the webhook is added (400), and at each delivery the server resolves the name itself, refuses it when any address is one of those, and connects only to the address it checked. A redirect is a failed delivery, never followed, so a receiver cannot point the server inside. `[webhooks] allowed_private_ranges` exists for tests and closed networks only, and is separate from `[notify]`'s, so an operator who lets the sink reach a private app does not let tenants reach it. Each request is signed like the event sink's, with HMAC-SHA256 over a timestamp and the raw body, but under the **webhook's own secret**: 256 random bits shown once when the webhook is added and never listed again, so one cache's receiver cannot forge another's notices. The server must sign with the secret, so it cannot keep a hash, as it does for tokens and invitations: the secret is stored as is in the `webhooks` table. No key the server holds is present on every deployment (the URL key is optional on S3, the claim-hash key optional), so a sealing key would be one more secret to provision for one benefit, a database dump without the key. What a stolen secret gives is small: it lets its holder forge notices to that one receiver, whose body carries ids and a label and asks the receiver to act only through the authenticated API. Deleting the webhook and adding it again replaces the secret. The body holds the cache id, the request id and the person's label for a join request, or the cache's byte figures for a quota notice: no tenant, token, ID token, descriptor or secret. Abuse bounds: 10 webhooks per cache, a 10 s limit and a 64 KiB answer cap per request, one task per webhook so a slow receiver holds up only its own deliveries, a backoff up to one hour, and a webhook that fails for 3 days with no delivery is disabled and its deliveries dropped. A listing shows the URL's host only, as the path or query often carries the receiver's own credential; refusals and log lines never quote the URL.
- **Disputed client ids.** A tenant can hold an (issuer, client id) pair that another customer owns, because a client id is not a secret. An operator with `audiences:write` releases the pair through `POST /admin/v1/audiences/release` only after suspending the holder, and only for the tenant named as the holder; the release is logged with the operator token's id. A released flow client id is cleared from the holder's sign-in. The released pair stays reserved for no tenant for 14 days, or is free at once with `skip_reservation` when the operator knows no token for the old holder is in use.
- **Join requests** carry a fresh ID token whose `nonce` is a hash of the cache and the device's descriptor, so the sign-in vouches for that device only. A token of the sign-in issuer must be for the tenant's loopback client id, which is the audience the owner's client pins. The owner's client (`approve`) verifies the token against the issuer pinned in `.oxabl/cache.toml`, with keys it fetches itself, before it adds anyone: a server that forges, replays or re-binds a request cannot get a key added without the issuer's signature over a nonce bound to its own descriptor.
- **The owner key in the browser.** An owner can keep their identity in an owner vault so the app can approve joins. The vault (above, "Owner vault") is sealed under a generated six-word passphrase from the EFF long list (about 77 bits); it holds the identity, the pinned owner keys, the `[login]` issuer and the roster high-water mark. The server keeps the sealed bytes and cannot open them: a stolen vault gives an attacker an offline guess at the passphrase under scrypt. Because the pins and the issuer are inside the vault, a server that swaps the roster, the vault or the issuer it names cannot change what the dashboard trusts, and the dashboard verifies every join request against the pinned issuer as `approve` does. The cost is the one every web password manager carries: the page's code comes from the server, so whoever controls the server can serve a page that steals the key the next time an owner unlocks it there. The page is locked down (operations.md, `[dashboard]`) and the owner identity never leaves the WebAssembly memory of a worker, but an owner who does not accept that risk keeps their key out of the browser and approves with `oxabl-cache approve` instead.
- **Sessions** are random, stored hashed, revocable at once, and listed per user.
- **Accounts of the hosted service** (the app with `HOSTED=true`, [hosted.md](hosted.md)) are the app's, not the server's: they hold no cache token and no grant. The app's session cookie is `HttpOnly`, its sessions are stored in its database, encrypted, and every form is a CSRF-protected post. Passwords are bcrypt hashes; a reset token is single-use, valid 60 minutes and stored as an HMAC; a verification link is signed and expires in 60 minutes. Social login runs the authorization code flow on the server with `state` and PKCE, at addresses fixed in the code, and binds a provider's subject to one account: an email never links an account that exists, and an email the provider did not verify is trusted for nothing. Linking or unlinking a provider needs a re-authentication of the last ten minutes, and the last way to log in stays. **Two-factor sign-in** (TOTP, RFC 6238) is optional for an account and required for an operator of the console. With it, every sign-in (password or provider) and every re-authentication asks for a code; the secret is encrypted at rest with the app's key and never shown after the setup, a code works once, wrong codes are limited for each account and each client address, and the ten recovery codes are stored as hashes and work once. A re-authentication of the last ten minutes, with the second factor when the account has it, guards linking a provider, turning two-factor sign-in off, the identity provider wizard, deleting an organization, changing its plan or opening the Stripe portal, and the operator console's writes. Sign-up, log-in, reset requests and new verification links are limited per client address. No password, reset token or provider code reaches a page. **Organizations** hold the app's own roles, which grant nothing on the cache server. Every organization route answers 404 to a non-member. An invitation link carries a 256-bit token stored as its SHA-256, works once for seven days, and only for the account whose verified email is the invited one; it reaches no page either. Each organization's cache session is kept apart in the browser session, and its tenant is the organization's, never the one a request names. **The identity provider wizard** creates an organization's tenant only for its owner, after a re-authentication of the last ten minutes. The app holds an operator token scoped to `tenants:read` and `tenants:write` and never puts it in a page, a prop, a log line or an error. A tenant under the organization's random public id (122 bits, used as a name only by this token) that an earlier lost answer left behind is adopted on 409 `exists`, only when its name matches exactly and it is `active`. The tenant is born with the owner's own fresh ID token as the proof of its sign-in pair, which the server checks; the app fetches no address the owner typed, and its single-use test sign-in is bound to the organization and the account ([hosted.md](hosted.md#the-identity-provider-wizard-and-provisioning)).
- **Presigned URLs** are bearer capabilities for one pack for 15 minutes; a leaked
  URL yields ciphertext only.
- **Why authentication is separate from encryption:** the server needs identities to
  enforce scopes, quotas and usage, and it must never hold key material. Splitting
  them means a stolen token yields only ciphertext and denial of service, and a
  stolen identity without a token yields nothing unless the bucket also leaks. The
  operator runs billing and abuse controls without keys.
- **Logging:** tokens, JWTs, OIDC claims, signed URL query strings and lookup ids are
  never logged. Logs carry request ids, tenant and cache ids, counts, sizes, statuses
  and durations.

## Performance cost

Measured single-core on this machine (Intel Xeon Platinum 8462Y+, Rust 1.99, release
build, `target-cpu=native`):

| Operation | Rate |
| --- | --- |
| AES-256-GCM, aws-lc-rs | 5,144 MB/s |
| ChaCha20-Poly1305, aws-lc-rs / RustCrypto | 1,689 / 1,109 MB/s |
| AES-256-GCM, RustCrypto | 1,347 MB/s |
| BLAKE3 | 3,842 MB/s |
| SHA-256 (SHA-NI) | 1,325 MB/s |
| Ed25519 sign / verify (`ed25519-dalek` `verify`) | 17.3 µs / 34.4 µs |
| Ed25519 `verify_strict` (used; rejects non-canonical S and small-order keys) | ~50 µs |
| Record seal (sign + AES), measured in `oxabl-cache-crypto` | 23.1 µs |
| Record open (AES + `verify_strict`), measured in `oxabl-cache-crypto` | 55.0 µs |
| Segment seal (zstd-3 + pad + AES + id), synthetic data | 169 MB/s |
| Segment open (id + AES + zstd decompress), synthetic data | 648 MB/s |
| Lookup-id derivation (keyed BLAKE3 of 32 bytes) | 0.08 µs |
| zstd-3 compress / decompress (synthetic data) | 196 / 989 MB/s |

Per scenario (0.93 GB sealed, 4.3 GB plain, 10,000 sets):

| Scenario | Security CPU | Wall-clock effect at 1 Gbit/s, 30 ms RTT |
| --- | --- | --- |
| Cold fetch | Segment ids 0.24 s, AES 0.18 s, signatures (`verify_strict`, record open at 55 µs) 0.55 s: ~1.0 core-s, ~0.13 s on 8 cores, overlapped with ~8 s of transfer | +1.2% bytes from padding (~0.1 s), ~2% in total |
| CI upload | Input check (BLAKE3 of 4.3 GB against the caller's hashes) 1.12 s, AES 0.18 s, ids 0.24 s, signing 0.17 s: ~1.7 core-s, next to 11 to 22 core-s of zstd | < 2% |
| Lookup of 20,000 keys | ids 1.6 ms; record verification (fetch mode only) 20,000 × 55 µs = 1.1 core-s, ~140 ms on 8 cores | ~0 in presence mode |

At 1 Gbit/s the whole security stack costs under 5% of wall-clock time, because
every flow is bound by bandwidth or round trips. On a same-region 10 Gbit/s link the
cold fetch becomes CPU-bound. Security is then ~19% of client CPU (1.0 of ~5.3
core-s; decompression is the rest), about 0.13 s of wall-clock time on 8 cores.
The strict verifier costs ~0.2 core-s more per cold fetch than plain `verify`, and
it is kept.

The zstd decoder's window limit is 128 MiB. A member who holds the key can
therefore make a decoder reserve up to 128 MiB per segment in flight. The client
bounds how many segments are in flight (client.md), and tightening the limit to the
segment's pledged content size is possible later, because the client knows the file
sizes when it compresses.
