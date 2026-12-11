# Protocol

HTTP API and byte formats, version 1. The control plane uses JSON. The data plane
(lookup, commit) uses the binary frames defined below, because a 10,000-id lookup is
320 KB as binary and about 900 KB as hex JSON, and its records are incompressible
ciphertext anyway.

## Conventions

- Base path `/v1`. A breaking change is a new path prefix and new format versions.
- TLS 1.3 only. `Authorization: Bearer <token>` on every call except object URLs,
  which carry their own signature.
- Binary content type: `application/vnd.oxabl-cache.v1`. JSON: `application/json`.
- Every response carries `x-request-id`. Clients may send one; the server
  replaces it if it is not 26 base32 characters.
- Binary integers are big-endian. `bytes16` and `bytes32` are fixed-length raw bytes.
  `str16` is a `u16` length followed by UTF-8.
- Every binary structure starts with a 4-byte ASCII magic, a `u8` version and a `u8`
  flags byte. Unknown versions, unknown flag bits, non-zero reserved bytes and
  trailing bytes are rejected.
- Ids in JSON and URLs are lowercase hex (pack ids 32 characters, segment and lookup
  ids 64). Cache ids are `c_` plus 26 base32 characters, encoding 16 random bytes.
  Tenant ids are `t_` plus 26 base32 characters.
- "base32" everywhere in this document is Crockford's alphabet
  (`0123456789abcdefghjkmnpqrstvwxyz`), lowercase, no padding. 16 bytes are read as
  one 128-bit big-endian integer and written as 26 characters, the first of which is
  `0` to `7`. Decoders accept only the lowercase canonical form, so every id has
  exactly one spelling.

### Error envelope

Every non-2xx response, binary endpoints included, is JSON:

```json
{"error": {"code": "quota_exceeded", "message": "cache over hard quota", "retryable": false, "request_id": "01jc4z5a9r0d6e7f8g9h0k1m2n"}}
```

A 409 also carries `error.reason`, which names the conflict: `pack_closed`,
`pack_changed`, `pack_incomplete`, `exists`, `last_operator_token`, `audience_held`, `holder_mismatch`, `holder_active`, `delete_hold` or `vault_version`. A `delete_hold` conflict also carries `error.deletable_at` (unix seconds, `null` while the tenant is active). A 400 carries `error.reason` `required_claim_needed` when a shared issuer would be registered or kept without a required claim (`…/oidc/issuers`, `…/sign-in`, tenant creation, the admins route); every other 400 has none. Clients act on `reason`, never on
`message`.

| Status | `code` | Retry |
| --- | --- | --- |
| 400 | `bad_request`, `unsupported_version`. Also returned for a missing `If-Match` where one is required (roster and dictionary PUT), and for a binary endpoint called without `content-type: application/vnd.oxabl-cache.v1` | no |
| 401 | `unauthenticated` (missing, expired or revoked credential, or a token or session of a deleted tenant) | after re-authenticating |
| 403 | `forbidden` (scope; also a bad or expired object-URL signature, with one generic message), `tenant_suspended` | no |
| 404 | `not_found` (also for another tenant's cache, and for a deleted cache or tenant) | no |
| 409 | `conflict` (natural-key clash, or a pack or vault conflict named in `reason`) | no |
| 412 | `precondition_failed` (`If-Match` on roster or dictionary) | after re-reading |
| 413 | `too_large` | no |
| 416 | `bad_request` (a `Range` outside the object, an end past the last byte, or several ranges) | no |
| 429 | `rate_limited`, with `Retry-After` | yes |
| 501 | `not_configured`: creating a workload policy on a server without `[keys] claim_hash_key_file` | no |
| 503 | `unavailable` (metadata or store down), with `Retry-After` | yes |
| 500 | `internal` | yes, with backoff |

Batch endpoints return 200 with per-item statuses. Whole-request errors are reserved
for authentication, malformed input and limits. Clients treat any error on a read
path as a miss.

### Limits

| Limit | Value |
| --- | --- |
| Lookup ids per request | 10,000 |
| Ids per sample request | 1,000 |
| Entries per commit, segments per pack | 2,000 |
| Pack size | 32 MiB (single PUT) |
| Files per artifact set; path length; total path bytes per set | 16; 1,024 bytes; 3,072 bytes |
| Sealed record | 4,096 bytes. Derived: 284 fixed bytes (72-byte header, 16-byte tag, 132-byte `OXEP` fields, 64-byte signature), plus 10 bytes per file, plus the paths. 284 + 16 × 10 + 3,072 = 3,516, which rounds up to 3,584. |
| Plaintext per artifact set (client-enforced on decode) | 64 MiB default, configurable up to 1 GiB |
| JSON body; roster | 1 MiB; 1 MiB and 1,000 members |
| Presigned URL lifetime; pending pack lease | 15 min; 1 h |
| Rate per tenant (default) | 50 requests/s sustained, burst 200, on `/v1` API routes. Object routes are excluded; their signed URLs are the limit. Unauthenticated requests are outside it (no tenant is known yet); a front proxy or the platform limits them. |

## Health

`GET /v1/health` on the public listener answers 204 with no body. It reads no
credential (any `Authorization` header is ignored), sits outside the tenant rate
limit, and touches no dependency: it says only that the process serves HTTP. An
unauthenticated, unlimited route that called the database or the store would be an
amplifier. Readiness, which does check the database and the store, lives on the
metrics listener (`/readyz`; operations.md, "Observability").

## Authentication

`POST /v1/auth/oidc` (no bearer) with `{"tenant": "t_…", "id_token": "<JWT>"}`.
The client takes `tenant` from `.oxabl/cache.toml`. A single-tenant server
(operations.md, `[tenancy]`) takes the call without `tenant`; a multi-tenant server
answers 400 without it. The token's `aud` must be one of the audiences of its own
issuer: `oxabl-cache:<tenant>` for every issuer of the tenant, and also, for the sign-in
issuer, the client id of the tenant's sign-in (`PUT /v1/tenant/sign-in`) and the active
client id of the device and loopback flows (`PUT /v1/tenant/sign-in/clients/{flow}`). A
workload token, such as one of GitHub Actions, carries `oxabl-cache:<tenant>`; a person's
sign-in token carries the client id of the tenant's registration at its IdP. The call returns 200 `{"token": "oxs_…", "expires_at": 1793000000, "grants": [{"cache": "c_…", "scopes": ["read", "write:trusted"]}]}`.
The exchange checks the token as follows:
- algorithm RS256 (2,048 to 8,192 bits), ES256 (P-256) or EdDSA (Ed25519); `none`,
  HMAC and every other `alg`, and any `crit` header, are refused at parse time;
- the token is at most 16 KiB;
- the key comes from the issuer's JWKS, with `use` equal to `sig` and a matching
  `alg` if present. A token without `kid` is tried only when exactly one key fits;
- `iss` exactly equals an issuer registered for the tenant (and is in the operator
  allowlist when one is set);
- the token was issued to one of the audiences of that issuer: `aud` is a string or an
  array of strings that holds it, and `azp` names it when `aud` has more than one member
  or `azp` is present (a token whose `aud` lists several clients, as Zitadel's does, counts
  for the client its `azp` names only; security.md, "Audience and `azp`"); an audience of
  another issuer of the tenant does not count;
- `exp`, `iat` and `sub` are required and `nbf` is optional, all within 60 s of skew;
- when the issuer has a required claim (see below), the token carries its value, as a
  scalar claim or as a string member of an array claim. This is checked before
  workload policies, access policies and the user lookup, so no policy, however broad,
  admits a token without it.

Then:
- **Workload session (1 h).** The token's scalar claims (strings, whole numbers,
  booleans) are matched against the tenant's workload policies; every condition of a
  policy must hold. Several matching policies give the union of their grants, and
  the oldest one is the session's principal.
- **Human session (12 h).** Otherwise, the token is checked against the tenant's
  access policies: a policy matches when the token comes from its issuer and its claim
  holds the policy's value, either as a scalar claim or as a string member of an array
  claim such as `groups` (at most 256 members are read). A registered, enabled user with
  that issuer and subject gets a session with their standing grants joined with the
  grants of every matching policy. A person who is not registered yet is registered at
  that moment when at least one policy matches, labelled with `preferred_username`,
  else `email`, else `sub`. Policy grants are worked out again at each exchange, so a
  person who leaves the group loses them at the next sign-in; standing grants set by an
  administrator stay. A disabled user is never registered again by a policy.
- **Pending flow client id.** When the token's audience is not accepted but is the
  pending (or `held`) own client id of the device or loopback flow, the token completes
  it first. It must prove the pair as `PUT /v1/tenant/sign-in` does (signed by the
  sign-in issuer, issued to that client id, the issuer's required claim, `iat` at
  most 10 minutes old, not used for a proof before), and its `sub` must be the subject of
  the administrator who named the client id. One transaction then records the token as
  used, makes the client id an accepted audience held by the tenant and marks it
  `active`, and the exchange goes on as for any token. When another tenant holds the pair
  or has it reserved, the client id becomes `held`, the token is used, and the answer is
  401. A token of another person, or of an issuer with pairwise subjects, completes
  nothing. Each such refusal is the same 401 as any other; the server writes a
  `sign_in_client_not_completed` line with the reason (operations.md, "Audit lines").
- **401.** Anything else, including an unknown tenant or one with no issuers. Every
  token failure gets the same 401 and the same message. A suspended tenant gets 403
  `tenant_suspended`.

Key sets are found through `<issuer>/.well-known/openid-configuration`, whose
`issuer` must equal the registered string, and then its `jwks_uri`. They are cached
per issuer URL for at most 1 h and shared by tenants, with one fetch at a time per
issuer. An unknown `kid` forces one refetch, unless the set was fetched less than
1 s ago. That cooldown means a stream of bad tokens cannot drive a fetch per
request, while a key rotation is still picked up within a second. A failed refetch
after the hour leaves no keys (fail closed). A failed forced refetch keeps the
still-valid set, and the token is refused.

`GET /v1/auth/login-config?tenant=t_…` (no bearer) answers what a browser, `login` or
`join` needs to start a sign-in: `{"tenant": "t_…", "issuer": "https://…", "client_id":
"…", "scopes": ["openid", "profile", "email"], "token_endpoint_origin": "https://…",
"jwks_uri_origin": "https://…", "clients": {…}}`. The client id is the sign-in's client
id, and `oxabl-cache:t_…` when the tenant set none. `clients` resolves the client of each
flow: `{"browser": {"client_id"}, "device": {"client_id", "state", "client_secret"?},
"loopback": {"client_id", "state", "client_secret"?}}`. A flow without its own client id
has the sign-in's client id and `state` `active`; a flow with one has it and its `state`,
`active`, `pending` (its first sign-in completes it, see Authentication) or `held`
(another tenant holds the client id). `client_secret` is there only when that flow's client
has a secret, and only in that flow: `login` and `join` run before a session exists, so the
secret is handed to anyone who asks, as an installed app ships its secret inside its
program (security.md, "Flow client ids and secrets"). The two origins (`scheme://host[:port]`) are
those of the `token_endpoint` and `jwks_uri` of the issuer's discovery document, fetched
through the same guard and cache as its keys; each is `null` when the document cannot be
fetched or does not name the endpoint. An unknown or suspended tenant and a tenant without
a sign-in issuer all answer the same 404. A single-tenant server answers without `?tenant=`;
a multi-tenant server answers 400 `tenant is required`.

`POST /v1/auth/admin-invite` (no bearer) with `{"tenant": "t_…", "invite": "oxi_…",
"id_token": "<JWT>"}` redeems an invitation to become the tenant's administrator (see
`/v1/tenant/admin-invites`; a single-tenant server takes the call without `tenant`). The
tenant is active, and the invitation is the tenant's, matches (compared in constant time)
and has not expired, been used or been revoked. The `id_token` proves the tenant's current
sign-in pair as `PUT /v1/tenant/sign-in` does: signed by the sign-in issuer, issued to
its client id, carrying the issuer's required claim, `iat` at most 10 minutes old, and not
used for a proof before. One transaction then deletes the invitation, records the token as
used, registers the token's subject as a user of the sign-in issuer (labelled as at
sign-in) or finds that user, and gives them the tenant-wide `tenant:admin` grant. A
disabled user is refused. Every refusal is 403 `forbidden` and leaves the invitation
unused. 201 `{"principal": "p_…"}` when the person was not a user yet, 200 when they were.
The server writes an `admin_bound` line (operations.md, "Audit lines") and raises an
`admin.bound` event (below, "Event sink"). The person then
signs in with `POST /v1/auth/oidc`. Like the other `/v1/auth/` routes, the call sits
outside the tenant rate limit; a front proxy limits it.

`DELETE /v1/auth/session` revokes the calling session (204).

Token formats: API tokens `oxc_<id 16 base32>_<secret 52 base32>`, sessions
`oxs_<…>`, operator tokens `oxo_<…>`, administrator invitations
`oxi_<id 26 base32>_<secret 52 base32>`. The prefixes allow secret scanning.

## The caller

`GET /v1/me` takes any credential and answers its tenant and every cache of it the
credential holds a scope on (every cache of the tenant for a tenant administrator, with
`scopes` empty where it holds none):

```json
{"tenant": "t_…", "principal": "…", "tenant_admin": false,
 "caches": [{"id": "c_…", "display_name": "…", "scopes": ["read", "write:personal"],
             "epoch": 3, "roster_version": 12, "quota": {"hard_bytes": …, "own_hard_bytes": …,
             "live_bytes": …, "pending_bytes": …, "stored_bytes": …, "reclaimable_bytes": …}}]}
```

Caches are sorted by display name. A cache listed here is not yet trusted: the client opens it
only with the pins of `.oxabl/cache.toml` or an invite.

## Cache data plane

All routes are under `/v1/caches/{cache}`. Scope `read` is needed unless noted.

### `GET /v1/caches/{cache}`

Scope `read` on the cache, or `tenant:admin` of its tenant: the answer holds no entry, so a
tenant administrator reads it for every cache of the tenant without a grant on it. Every
other route of the cache keeps its scope.

```json
{"id": "c_…", "display_name": "…", "epoch": 3, "roster_version": 12,
 "dictionary_version": 2,
 "store": {"kind": "s3", "if_none_match": true, "checksum_sha256": false},
 "limits": {"lookup_ids": 10000, "commit_entries": 2000, "pack_bytes": 33554432},
 "quota": {"hard_bytes": 21474836480, "own_hard_bytes": null, "live_bytes": 5368709120,
           "pending_bytes": 0, "stored_bytes": 7516192768, "reclaimable_bytes": 2147483648}}
```

`hard_bytes` is the cache's hard quota in force, resolved at every check: the smaller of its
own limit `own_hard_bytes` and the tenant's hard quota; with `own_hard_bytes: null`, the
tenant's hard quota, or `[defaults] hard_quota` for a tenant without one. `own_hard_bytes` is
the own limit as stored: after the tenant's quota is lowered below it, it is above
`hard_bytes`, and it is in force again once the tenant's quota rises above it. The tenant's hard quota also bounds every
upload of its caches together (operations.md, "Quotas").

`live_bytes` drives eviction and admission. `stored_bytes` is what occupies storage
and is billed. `reclaimable_bytes` is the part of it that compaction and the sweep
will free: dead segment bytes inside live packs, plus every byte of packs in grace.
It excludes the framing of live packs (header, footer, trailer), which is never
freed, so `stored_bytes = live_bytes + pending_bytes + reclaimable_bytes + framing`.

### `GET|PUT /v1/caches/{cache}/roster`

GET returns the `OXRS` bytes with `ETag: "v<version>"`. PUT needs `cache:admin` and
`If-Match: "v<current>"`. A new cache has roster version 0 and epoch 0, meaning
"no roster yet". GET then answers 404, and the first PUT carries `If-Match: "v0"`.
The body's version must be `current + 1`. Its epoch must be `current` or
`current + 1`, except for the first roster, which must be version 1 with epoch 1. At
least one of its signatures must verify under an owner key registered for the cache. It answers 204 on success, 412 on a stale
`If-Match`, and 400 on a malformed, unsigned or out-of-range body. Clients still
verify the signature against their own pinned keys.

### `GET|PUT /v1/caches/{cache}/dictionary`

PUT takes the raw `OXDP` pointer. It needs `write:trusted` and
`If-Match: "v<current>"`, where version 0 means no pointer yet.

GET needs `read` (any read principal) and answers `200 application/json` with
`ETag: "v<pointer version>"`:

```json
{"pointer": "<standard base64 of the OXDP bytes>",
 "location": {"pack_id": "<32 hex>", "url": "<presigned GET URL of the pack>",
              "expires_at": 1793000900, "offset": 24, "length": 2000}}
```

`offset` and `length` are the dictionary segment's absolute range in the pack, as in
`OXLR`'s dictionaries list, and the URL serves a ranged GET like any pack URL. GET
answers 404 while there is no pointer, or when the pointer's segment is no longer
live. Clients trust neither field. They verify the pointer (signature by a `ci` or
`owner` key of the current roster, epoch equal to the roster's epoch), and then the
segment's BLAKE3 against the pointer's `dict_segment_id`.

The pointer's rules on PUT:
- its version must be `current + 1`;
- its epoch must equal the cache's current epoch, which is the current roster's
  epoch (clients check the same);
- its signer must be a `ci` or `owner` key of the current roster, so a pointer needs
  a roster first;
- the named segment must be a live (`dead_since IS NULL`) `dictionary` segment of
  this cache.

The server removes the pointer row when its dictionary is condemned by a confirmed
corruption (architecture.md, "Report"). The next pointer then starts again at
version 1. The pointer counts as a reference to its segment; moving it releases the
previous dictionary to the usual mark rules (architecture.md, "Mark").

Publishing has two steps:
1. Upload and commit a `trusted` pack whose segment table lists the dictionary
   segment with kind 1, and no entries. The commit credits it as live although no
   entry names it.
2. `PUT` the pointer naming that segment.

A dictionary segment that no pointer and no entry has referenced within the grace
is marked dead.

### `POST /v1/caches/{cache}/lookup`

Request `OXLQ`, response `OXLR`. Flag bit 0 asks for records (fetch mode); bit 1
asks for presigned GET URLs, one per pack involved. Without bit 0 the response
carries presence only (plan mode). Every hit updates the entry's `access_day` (in
`entry_access`, at most once a day). The
call is safe to retry.

### `GET /v1/caches/{cache}/sample?namespace=trusted&n=<count>`

Scope `read`. Answers `200 application/json`:

```json
{"ids": ["<64 hex lookup id>", "…"]}
```

The ids are live entries of the trusted namespace: the ids that follow a random point
of the id space, wrapping around, in ascending order, at most `n`. A cache with fewer
live trusted entries returns all of them, and an empty cache returns `{"ids": []}`.
Lookup ids are keyed hashes, so neighbours in the id space are unrelated entries. The
ids are rows the server already holds, so the route tells it nothing new; it tells the
caller ids that only a key holder could compute. `n` is 1 to 1,000. A missing,
non-numeric, zero or larger `n`, or a `namespace` other than `trusted`, is 400
`bad_request`. The client looks the ids up with `OXLQ` in fetch mode and verifies each
record, segment and signature as for any fetch, so the server's answer is a hint, never
trusted.

### `POST /v1/caches/{cache}/uploads`

Needs `write:trusted` or `write:personal`, matching `namespace`.

```json
{"namespace": "trusted",
 "packs": [{"client_ref": "9f3c…(32 hex)", "size": 13107200, "sha256": "base64…"}]}
```

When the cache info reports `store.checksum_sha256: true`, `sha256` is **required**
for every pack, and the server signs it into the PUT URL, so the store refuses
different bytes. A request in which any pack lacks `sha256` is refused whole, with 400
`bad_request` ("sha256 is required: the store verifies checksums"), and nothing is
reserved. When the capability is false, `sha256` is ignored. The response, in request
order:

```json
{"packs": [
  {"status": "ok", "pack_id": "a1b2…", "url": "https://…", "method": "PUT",
   "headers": {"content-length": "13107200", "if-none-match": "*", "x-amz-checksum-sha256": "…"},
   "expires_at": 1793000900},
  {"status": "committed", "pack_id": "c3d4…"},
  {"status": "quota_exceeded"}
]}
```

`client_ref` is 16 random bytes per pack, unique per `(cache, uploader, client_ref)`.
If a repeat finds its pack `deleting`, or still `pending` with an expired lease, the
whole request gets 409 `conflict` with `pack_closed`; the client starts again with
a fresh `client_ref`. Repeating it while the pack is `pending`
and has never been committed returns the same `pack_id` with a fresh URL, so retries
never strand quota. Repeating it after the first commit returns `committed` and no
URL. No PUT URL is ever issued for a committed pack. The `if-none-match` and checksum
headers appear only when the store supports them (`store.if_none_match`,
`store.checksum_sha256`).

### `PUT <url>` (object store, or the server's object route in local-disk mode)

The body is the `OXPK` bytes, with exactly the signed headers. S3 stores answer
200 when the object is durable. The local route answers 200 after fsync and rename,
400 if the size differs, and 409 if the pack is no longer `pending`.

### `POST /v1/caches/{cache}/packs/{pack_id}/commit`

Request `OXCM`, response `OXCA`. Needs `write:trusted` or `write:personal` matching
the frame's namespace, and the caller must be the principal that uploaded the pack.
Both are checked first, before any pack lookup or store request, including for a
repeat; a failure gets 403. Each pack is committed exactly once. The pack must be in
the namespace named by the frame and be `pending`, with one exception: a repeat of
its commit. That pack must be present at exactly the
declared size, or the server answers 409 `conflict` with `pack_incomplete`.

A repeat of the commit of an already-committed pack (keyed by pack id) is handled
first:
- if the object's ETag differs from the one recorded, the server answers 409
  `pack_changed` and queues a scrub;
- if the request body's BLAKE3 equals the recorded digest, it returns the recorded
  `OXCA` bytes unchanged;
- otherwise it answers 409 `pack_closed`.

Retries therefore see exactly the first answer, even after the pack's segments have
died, the pack has closed, or GC has run. Per-entry statuses:

| Status | Meaning |
| --- | --- |
| 0 `committed` | Inserted. |
| 1 `exists` | Another write won; this segment is dead. |
| 2 `invalid` | Malformed record header, wrong epoch, segment index out of range, an entry naming a `dictionary` segment as its own, or a segment id already recorded in the cache. |
| 3 `missing_dictionary` | `dict_id` names no live `dictionary` segment of this cache. |

Retrying a commit is safe and returns byte-identical statuses.

### `POST /v1/caches/{cache}/urls`

`{"packs": ["a1b2…"]}` returns `{"urls": {"a1b2…": {"url": "…", "expires_at": …}}}`,
for refreshing expired GET URLs. Packs the caller cannot read are omitted.

### `POST /v1/caches/{cache}/reports`

`{"pack_id": "…", "segment_id": "…", "kind": "hash_mismatch"}` returns 202. The server
verifies the report itself before acting (architecture.md, "Report").

### `POST|GET /v1/caches/{cache}/telemetry`

Scope `read`. POST takes one sealed report, an `OXTL` frame of at most 1,024 bytes, as
`application/vnd.oxabl-cache.v1`, and answers 201 `{"seq": 17}`. The server checks only the
frame's outer shape (magic, version, flags, a body longer than a tag); anything else is 400.
It keeps the newest 4,096 reports of a cache, none older than 30 days.

GET `?after=<seq>&limit=<n>` (`after` defaults to 0, `limit` to and at most 1,000) answers
the reports after `after`, oldest first, and the cursor of the next page:

```json
{"reports": [{"seq": 18, "received_at": 1793000000, "body": "<base64 OXTL>"}], "next": 18}
```

An empty page keeps `next` equal to `after`.

### `POST /v1/caches/{cache}/purge`

Needs `cache:admin`. `{"below_epoch": 4}` or `{"namespace": "personal", "user": "me"}`
returns 202 `{"entries_marked": 10342}`.

### `…/v1/caches/{cache}/join-requests`

A signed-in person's device asks to be added to the roster, and an owner's client decides.

- `POST /v1/caches/{cache}/join-requests` `{"descriptor": "oxabl-cache-member-1…", "id_token": "<JWT>"}` answers 201 `{"id": "j_…", "state": "pending"}`. The caller is a user session with `read` on the cache (403 otherwise). The server verifies `id_token` as in an exchange (401 when it fails), requires its issuer and subject to be the caller's (403), requires its `nonce` claim to equal the join nonce of the descriptor (400): the lowercase hex BLAKE3 hash of the bytes `oxabl-cache v1 join`, the cache id's 16 bytes, and the descriptor text, and, for a token of the sign-in issuer, requires it to be issued to the tenant's loopback client id (Authentication): the loopback flow's own client id, else the sign-in's (400 "the ID token is not for the tenant's loopback client"). The owner's client stays the authority; this check is earlier feedback. A new request replaces the caller's pending one for the cache; a cache holds at most 256 pending requests (400 beyond).
- `GET /v1/caches/{cache}/join-requests?state=pending|approved|rejected` (default `pending`, `cache:admin`) answers `{"requests": [{"id", "principal", "label", "descriptor", "id_token", "created_at", "state", "decided_at"}]}`, oldest first, at most 256, from the last 14 days.
- `POST /v1/caches/{cache}/join-requests/{id}/state` `{"state": "approved" | "rejected"}` (`cache:admin`) answers 204, 404 for an unknown request and 409 when it is already decided.

The server cannot be trusted to say who asked: an owner's client fetches the issuer's keys itself, verifies the ID token's signature, issuer, audience and age, recomputes the nonce from the descriptor, and only then adds the member to the roster.

### `…/v1/caches/{cache}/webhooks`

A cache's customer webhooks: HTTPS URLs that hear of the cache's events (below, "Customer webhooks"). Every call needs `cache:admin` on the cache (403 otherwise), from a session or a token; a tenant administrator needs it too.

- `POST /v1/caches/{cache}/webhooks` `{"url": "https://…", "events": ["join_request.created"]}` answers 201 with the webhook as listed, plus `url` and `secret`. `events` is optional: the default is every kind a webhook can hear of, `join_request.created`, `quota.warning` and `quota.full`. The URL must be `https` on port 443, without a user or a password, and must not name a private, loopback, link-local or metadata address (400 otherwise; the message never quotes the URL). A name is checked when it is resolved, at each delivery. The `secret` is 64 lowercase hex characters (256 random bits): the server shows it this once and never again. A cache holds at most 10 webhooks (400 beyond).
- `GET /v1/caches/{cache}/webhooks` answers `{"webhooks": [{"id": "w_…", "host": "hooks.example.com", "events": […], "created_by": "p_…", "created_at": …, "last_attempt_at": … | null, "last_status": "delivered" | "<reason>" | null, "failures": 0, "disabled_at": … | null}]}`, oldest first. It shows the URL's host only: the path or query of a receiver's URL often holds a credential of its own. It never shows the secret. `failures` counts failed attempts since the last delivery; `last_status` is `delivered` or the reason of the last failure (as in the `outcome` label of `oxabl_cache_webhook_deliveries_total`, operations.md).
- `PATCH /v1/caches/{cache}/webhooks/{id}` `{"enabled": true}` enables a disabled webhook again, as if it had never failed, and answers 200 with the webhook as listed. Deleting and adding it again does the same with a new secret.
- `DELETE /v1/caches/{cache}/webhooks/{id}` answers 204, or 404 for an unknown webhook. Its undelivered deliveries go with it. Deleting the cache or the tenant deletes its webhooks and their deliveries at once.

### `…/v1/caches/{cache}/vault`

An owner's key, sealed by the owner's browser, kept so that the owner can open it from any browser. The vault is an age file (scrypt) that the client seals with a passphrase the server never sees. The server stores the bytes and cannot open them. Each principal has at most one vault for each cache, and every call reaches only the caller's own: there is no route to another principal's vault, not even for a tenant administrator. All three calls need `cache:admin` on the cache (403 otherwise), from a session or a token. Every answer carries `Cache-Control: no-store`.

- `GET` answers 200 `{"version": 2, "vault": "<base64>", "updated_at": 1790000000}` (standard base64 with padding, `updated_at` in unix seconds) or 404 when the caller has none.
- `PUT` `{"version": 2, "vault": "<base64>"}` answers 200 `{"version": 2, "updated_at": 1790000000}`. The server stores the vault only when `version` is exactly the stored version plus one, and 1 when there is none. Otherwise it answers 409 with `reason: vault_version`, and the message names the stored version. It answers 400 when the base64 is bad, the vault is empty or longer than 65,536 bytes, or the bytes do not start with the age header `age-encryption.org/v1` and a newline (a cheap test that this is a sealed vault, not a proof).
- `DELETE` answers 204, or 404 when the caller has none. The next `PUT` starts at version 1 again.

Deleting the cache or the tenant removes the vaults with it.

### Local-disk object route

`PUT|GET /v1/caches/{cache}/objects/{pack_id}?exp=<unix>&sig=<base64url>`, where
`sig = HMAC-SHA256(url_key, method "\n" path "\n" exp "\n" content-length)`. The
four fields are joined with a newline byte (0x0A): `method` in upper case, `path`
without the query, `exp` and the content length in decimal ASCII. For GET the
content length is the empty string, so the message ends with `\n`. The separators
keep the digits of `exp` and the length apart. A bad signature or an expired URL
gets 403 `forbidden`. GET honours a single `Range: bytes=a-b` (206); a range outside
the object, an end past the last byte, or several ranges get 416 with code
`bad_request`. A PUT must carry the signed `Content-Length`, equal to the reserved
size.

## Tenant administration (JSON, scope `tenant:admin`)

| Route | Purpose |
| --- | --- |
| `GET, POST /v1/tenant/caches` | List, or create (display name, retention days, quota, at least one owner public key). A listed cache is `{"id", "display_name", "retention_days", "hard_bytes", "own_hard_bytes", "epoch", "roster_version", "live_bytes", "pending_bytes", "created_at"}`, with `hard_bytes` and `own_hard_bytes` as in `GET /v1/caches/{cache}`. A create's `hard_bytes` is the cache's own limit, more than 0 and at most the tenant's hard quota (400); without it the cache follows the tenant's hard quota. The same create again answers 200 only when its `hard_bytes` is absent or equals the stored own limit: a cache created without `hard_bytes` and created again with one is 409 `exists`, so a client that retries a create sends the same body. A tenant holds at most `[defaults] max_caches` caches that are not deleted (403 `quota_exceeded` for one more); the same create again is not counted. |
| `DELETE /v1/tenant/caches/{cache}` | 202 with no body. The cache is tombstoned at once: from then on every data route for it, including object URLs already issued, answers 404, and a second DELETE answers 404. Its bytes and rows are removed by the GC teardown after the grace (architecture.md). The name stays taken until the teardown finishes. Usage ledger rows remain. |
| `PUT /v1/tenant/caches/{cache}/quota` | Sets the cache's own hard quota: `{"hard_bytes": 53687091200}`, more than 0 and at most the tenant's hard quota (400 `bad_request`, naming the tenant's quota when it is above it), or `{"hard_bytes": null}`, which clears it so the cache follows the tenant's again. The field is required (400 without it). 200 with the cache as `GET /v1/tenant/caches` lists it; 404 for a cache of another tenant. Each change writes a `cache_quota_changed` audit line (operations.md, "Audit lines"). |
| `GET, PUT /v1/tenant/caches/{cache}/owner-keys` | The owner public keys the server uses to check roster signatures. |
| `GET, POST /v1/tenant/tokens`; `DELETE /v1/tenant/tokens/{id}` | The secret is returned once on creation. |
| `GET, POST /v1/tenant/users`; `DELETE /v1/tenant/users/{id}` | Human principals, keyed by issuer and subject. Deleting a user revokes their sessions. |
| `GET, PUT /v1/tenant/grants` | Principal × cache × scopes. A PUT that gives a principal `tenant:admin` it did not hold writes an `admin_bound` line and raises an `admin.bound` event. |
| `GET, POST /v1/tenant/admin-invites`; `DELETE /v1/tenant/admin-invites/{id}` | Invitations to become the tenant's administrator, for a person who may never have signed in. POST `{"expires_in_hours"?}` (1 to 168, default 24) returns 201 `{"id": "i_…", "invite": "oxi_…", "created_by", "created_at", "expires_at"}`; `invite` holds a 256-bit secret, is shown this once and is stored only as a hash. A tenant has at most 16 pending invitations (400 for the 17th). GET lists the pending ones without their text. DELETE revokes one (204, 404 when it is unknown or already used). The invitee redeems it with `POST /v1/auth/admin-invite`; a used or revoked invitation is deleted. |
| `GET, POST, DELETE /v1/tenant/oidc/issuers` | The tenant's issuers. POST `{"issuer": "https://…", "shape": "github" \| "gitlab" \| "custom", "id_claims": ["…"]}` (`shape` defaults to `custom`; `id_claims` is required for `custom`). 201 when new, 200 when identical, 409 for the same issuer with another shape or claims, 400 when the SSRF guard or the operator allowlist refuses it (one generic message). The Entra ID `common` and `organizations` issuers (`https://login.microsoftonline.com/common/v2.0` and the like) get 400 with their own message: their discovery `issuer` is a template that no token carries; register `https://login.microsoftonline.com/<tenant id>/v2.0`. `"required_claim": {"claim": "hd", "value": "example.com"}` restricts the issuer to one organization: every token of the issuer must then carry the value for this tenant, as a scalar claim or as a member of an array claim (Authentication). The value is stored only as a keyed hash (501 `not_configured` without `[keys] claim_hash_key_file`). A shared issuer needs one: without it the answer is 400 `bad_request` with `"reason": "required_claim_needed"`, a code that clients match instead of the message. The same code answers any change that would leave a shared issuer without a claim (`PUT /v1/tenant/sign-in` with `"required_claim": null`, tenant creation, the admins route). The shared issuers are `https://accounts.google.com`, `https://gitlab.com`, `https://token.actions.githubusercontent.com`, the Entra ID consumer tenant (`https://login.microsoftonline.com/9188040d-6c67-4c5b-b112-36a304b66dad/v2.0` and `https://sts.windows.net/9188040d-6c67-4c5b-b112-36a304b66dad/`) and the issuers of `[oidc] shared_issuers` (case and a trailing slash do not matter). A registration with another required claim is a 409. Each issuer in GET and POST lists its `audiences` (`oxabl-cache:<tenant>`, and the sign-in's client id for the sign-in issuer) and `required_claim` (`{"claim": "hd"}`, never the value, or `null`). GET also lists `token_endpoint_origin` and `jwks_uri_origin` per issuer, as `GET /v1/auth/login-config` does (`null` when unknown), so that a page can allow the origins it calls to check a pair. DELETE `{"issuer": "…"}` returns 204 and revokes every session opened through its policies and users; a client id it accepted stays reserved as after `DELETE /v1/tenant/sign-in`. |
| `GET, POST, DELETE /v1/tenant/oidc/policies` | Workload trust policies. POST `{"name": "…", "issuer": "…", "claims": {"repository_id": 123456789, "ref": "refs/heads/main"}, "grants": [{"cache": "c_…", "scopes": ["read", "write:trusted"]}]}`. Claim values are a string, an integer or a boolean, compared as text, and stored only as keyed hashes. 201, 200 for an identical policy, 409 for the same name with other content. 400 when no immutable id claim is matched, when an admin scope is requested (only `read`, `write:personal`, `write:trusted`), or when the issuer is not registered. 501 `not_configured` without `[keys] claim_hash_key_file`. GET lists names, issuers, claim names and grants, never values. DELETE `{"name": "…"}` returns 204 and revokes the policy's sessions. |
| `GET, POST, DELETE /v1/tenant/access-policies` | Who may sign in, and what they get. POST `{"name": "readers", "issuer": "https://…", "claim": "groups", "value": "/oxabl-readers", "grants": [{"cache": "c_…", "scopes": ["read"]}]}`. Grants `read` and `write:personal` only (400 otherwise); the issuer must be registered (400). The value is stored only as a keyed hash; GET lists names, issuers, claim names and grants, never values. 201, 200 for an identical policy, 409 for the same name with other content; at most 64 per tenant. 501 `not_configured` without `[keys] claim_hash_key_file`. DELETE `{"name": "…"}` returns 204; sessions it granted run to their end. Deleting the issuer deletes its policies. |
| `GET, PUT, DELETE /v1/tenant/sign-in` | The issuer people sign in with and the client id of the tenant's registration at it, which `GET /v1/auth/login-config` reports. PUT `{"issuer": "https://…", "client_id": "…", "id_token": "<JWT>", "required_claim"?}` returns 204. The issuer must be registered (400). `required_claim` `{"claim", "value"}` replaces the issuer's required claim, `null` removes it (400 on a shared issuer, which always keeps one), and without the field the stored one stays; 501 `not_configured` without the claim hash key. The client id is 1 to 256 printable ASCII characters; one that starts with `oxabl-cache:` must be the tenant's own default (400). The `id_token` proves the pair: signed by the issuer, issued to the client id (`aud` holds it, and `azp` names it when `aud` has several members or `azp` is present; Authentication), carrying the issuer's required claim as it will be after the PUT, `iat` at most 10 minutes old, and its `jti` (or the token's hash, without `jti`) not used for a proof before; otherwise 403 `forbidden`, and nothing changes. A pair another tenant holds, or released less than 14 days ago, answers 409 `audience_held`; one tenant's issuer accepts a client id at a time across the server. The previous client id is released. Flows without their own client id follow the new one; a flow whose own client id is the new client id loses its own; a new issuer clears both flow client ids and releases them. GET answers `{"issuer", "client_id", "required_claim", "clients"}` or 404; `required_claim` is `{"claim": "hd"}` (the name, never the value) or `null`, as in the issuers list. `clients` is the one of `login-config`, but each of `device` and `loopback` has `pending_until` (unix seconds, `null` unless pending) and `secret_set` instead of the secret, which this route never shows. DELETE returns 204 and releases the client ids: for 14 days only this tenant may take them again, so that sign-in tokens minted for them expire before another tenant could accept them. Deleting the issuer clears the sign-in and releases its client ids; deleting the tenant releases them for no tenant. |
| `PUT, DELETE /v1/tenant/sign-in/clients/{flow}` | The own client id of the `device` flow (`login`) or the `loopback` flow (`join`), at the sign-in issuer, for an IdP that needs a client per kind of app. A flow without one uses the sign-in's client id. Tenant admin. PUT `{"client_id": "…", "id_token"?: "<JWT>", "client_secret"?: "…" \| null}`. With `id_token`, proven at once with the rules of `PUT /v1/tenant/sign-in` (403 when the proof fails): the client id becomes an accepted audience of the sign-in issuer, held by the tenant, `active`; 204. Without `id_token`, a new client id is `pending`: 202 `{"state": "pending", "pending_until": …}`. A pending client id is no accepted audience and reserves nothing; it is bound to the caller's subject, and only that person's first sign-in with it completes it within 24 hours (Authentication); after that it is gone and the flow uses the sign-in's client id again. Only a person who signs in at the sign-in issuer names a client id without `id_token`: a tenant token gets 403. A client id the tenant already holds (the other flow's) is `active` at once. The same client id again without `id_token` changes only the secret, needs no proof and keeps the state; 204. `client_secret` sets or replaces the secret, `null` removes it, and without the member it stays while the client id stays (a new client id without it has none); a secret is 1 to 256 printable ASCII characters (400). The sign-in's own client id clears the flow's own one (as DELETE does); with a secret it is a 400. 409 `audience_held` when another tenant holds the pair or released it less than 14 days ago; 404 without a sign-in; 400 for a bad client id or a flow other than `device` and `loopback`. The flow's previous client id is released into the 14-day reservation unless the other flow still uses it. DELETE returns 204: the flow uses the sign-in's client id again, and its own is released likewise. Each change writes a `sign_in_client_changed` line with the flow, the client id and `secret_set`, never the secret (operations.md, "Audit lines"). |
| `GET /v1/tenant/usage?month=2026-10` | The tenant's own usage. |

Creates use natural keys (name, issuer URL): re-posting identical content returns
200, and different content returns 409.

Immutable id claims by issuer shape. A policy must match at least one of these
exactly:

| Shape | Immutable id |
| --- | --- |
| `github` | `repository_id`, or `repository_owner_id` together with `repository` |
| `gitlab` | `project_id`, or `namespace_id` together with `project_path` |
| `custom` | one of the claims declared in `id_claims` at registration (at least one) |

## Operator administration

A separate listener (default `127.0.0.1:9091`) with operator tokens. An operator token is unscoped (the token `init` mints, and any token created without `scopes`) or scoped. An unscoped token reaches every route. A scoped token reaches only the routes of its scopes and gets 403 `forbidden` on every other route:

| Scope | Routes |
| --- | --- |
| `tenants:read` | `GET /admin/v1/tenants`, `GET /admin/v1/tenants/{t}` |
| `tenants:write` | `POST /admin/v1/tenants` (with `admin` only), `PATCH /admin/v1/tenants/{t}`, `PUT /admin/v1/tenants/{t}/quota` |
| `tenants:delete` | `DELETE /admin/v1/tenants/{t}`, after the delete hold |
| `tenants:admins` | `POST /admin/v1/tenants/{t}/admins`; this route also needs an unscoped token, so the scope alone opens nothing yet |
| `tenant-tokens` | `POST /admin/v1/tenants/{t}/tokens` |
| `scrub` | `POST /admin/v1/caches/{c}/scrub` |
| `usage` | `GET /admin/v1/usage` |
| `health` | `GET /admin/v1/health` |
| `tokens` | `GET, POST /admin/v1/operator-tokens`, `DELETE /admin/v1/operator-tokens/{id}` |
| `audiences:write` | `POST /admin/v1/audiences/release` |

With `[server] admin_on_public = true` the same routes are also served on the public listener, to scoped tokens only. There a request under `/admin/v1` is checked before routing: without a valid operator token it gets 401 `unauthenticated`, and with an unscoped token 403 `forbidden`, whatever the path. Each such refusal spends one token of a bucket shared by all callers (a burst of 20, then 1 per second); while the bucket is empty, every request under `/admin/v1` there gets 429 `rate_limited` with `Retry-After`. With `metrics_token_env` as well, `GET /metrics` is served there to the bearer that equals that token, 401 otherwise.

| Route | Purpose |
| --- | --- |
| `GET /admin/v1/tenants`; `GET /admin/v1/tenants/{t}` | List the tenants, or read one. A tenant is `{"id", "name", "status", "hard_bytes", "egress_bytes", "rate", "burst", "created_at", "suspended_at"}` (the name follows the [tenant name rule](#tenant-names), for a tenant created since the rule; older names are kept as they were); `suspended_at` is when the tenant went from `active` to `suspended` (unix seconds), `null` while it is active. |
| `POST /admin/v1/tenants` | Create a tenant: `{"name", "hard_bytes"?, "egress_bytes"?, "rate"?, "burst"?, "admin"?}`. The name follows the [tenant name rule](#tenant-names); a name the rule refuses is a 400 `bad_request` that states the rule, with or without `admin`. The name is the natural key, compared ignoring ASCII case: the identical request again is a 200, and a name that differs only in letter case is a 409 `exists`. Without `admin` it needs an unscoped token. With `"admin": {"issuer", "client_id", "id_token", "required_claim"?}`, one transaction creates the tenant with its limits, registers the issuer (vetted as for the admins route, `custom` with `sub` as its id claim), makes (issuer, client id) the tenant's sign-in and binds the token's subject as the tenant's administrator. `id_token` must be signed by the issuer for exactly `client_id`, at most 10 minutes old and never used before (403 otherwise); a pair another tenant holds or reserved is 409 `audience_held`. A failure creates nothing. 201 with the tenant, an `admin_bound` audit line (`via: tenant_creation`, with the operator token's id) and an `admin.bound` event; the same request with the same `id_token` again is 200 with the same tenant; the same `id_token` for another name is 403; a name another request took is 409 `exists`. `required_claim` `{"claim", "value"}` becomes the issuer's required claim (see `/v1/tenant/oidc/issuers`), which the `id_token` must carry (403 otherwise); a shared issuer needs one (400, reason `required_claim_needed`), and without the claim hash key it is a 501. `"clients": {"device"?: {"client_id", "client_secret"?}, "loopback"?: {…}}` names the own client ids of the device and loopback flows: each is stored `pending`, bound to the subject of `id_token`, until that person's first sign-in with it (see `PUT /v1/tenant/sign-in/clients/{flow}`); one equal to `client_id` is stored as no own client id, and with a secret is a 400. The `admin_bound` line lists them as `device_client_id` and `loopback_client_id`, never a secret; the `admin.bound` event does not change. Any other field of `admin` is a 400. |
| `PATCH /admin/v1/tenants/{t}` | `{"status": "active" \| "suspended"}`. Suspending an active tenant stamps `suspended_at` with the server's clock; suspending a suspended tenant keeps it; resuming clears it. |
| `DELETE /admin/v1/tenants/{t}` | 202 with no body. The tenant and all its caches are tombstoned in one transaction. From then on its tokens and sessions get 401, it is neither listed nor patchable, and a second DELETE gets 404. The GC teardown removes its caches' bytes and rows, then its own rows (policies, issuers, tokens, sessions, grants, users), after the grace. The name is freed once the teardown finishes. Usage ledger rows remain. An unscoped token deletes at once. A scoped token deletes only a tenant `suspended` for at least 30 days by the server's clock; before that it gets 409 `reason: delete_hold` with `deletable_at` (`suspended_at` plus 30 days, `null` for an active tenant). |
| `GET, POST /admin/v1/operator-tokens` | List operator tokens, without secrets (with `revoked_at` and `scopes`, `null` for an unscoped token); or create one (`{"name": "…", "expires_in_days": n, "scopes": ["…"]}`), returning the secret once. Without `scopes` the token is unscoped; an empty list or an unknown name is a 400. A scoped caller creates only a scoped token whose scopes it holds itself (403 otherwise). |
| `DELETE /admin/v1/operator-tokens/{id}` | Revoke (204); the token gets 401 on its next call. Revoking the last token that is still valid is refused with 409 `reason: last_operator_token`, because `init` will not mint again once a token exists: mint a second token first. A scoped caller cannot revoke an unscoped token (403). |
| `PUT /admin/v1/tenants/{t}/quota` | Live-byte quotas (soft and hard), monthly egress, rate. |
| `POST /admin/v1/tenants/{t}/admins` | Unscoped tokens only (headless bootstrap and lockout recovery). `{"issuer": "https://…", "subject": "…"}` makes that OIDC subject the tenant's administrator, with a tenant-wide `tenant:admin` grant. `{"issuer", "client_id", "id_token", "required_claim"?}` instead binds the token's subject and makes (issuer, client id) the tenant's sign-in, with the proof rules of tenant creation; `required_claim` replaces the issuer's, without it the stored one applies, and a shared issuer needs one; the tenant's previous client id is released into the reservation. With this form, `clients` names pending flow client ids as at tenant creation; one equal to the flow's own client id already keeps its state, and a flow it does not name keeps its own client id while the issuer stays. 201 `{"id": …}` when new, 200 with the same id when it already is, 409 if that subject exists with another role. A 201 writes an `admin_bound` audit line (`via: operator`, with the operator token's id; operations.md, "Observability") and raises an `admin.bound` event. An issuer not yet registered for the tenant is vetted (SSRF guard, operator allowlist; 400 if refused) and registered as `custom` with `sub` as its id claim; the `subject` form refuses to register a shared issuer (400, reason `required_claim_needed`), which needs a required claim. Operator tokens only; a tenant token gets 401. |
| `POST /admin/v1/tenants/{t}/tokens` | Create a `tenant:admin` token for the tenant; the secret is returned once (`oxabl-cache-admin tenant bootstrap-admin` and `token create --tenant`). |
| `GET /admin/v1/usage?month=2026-10&format=csv` | One row per tenant, cache and metric: `month,tenant,cache,metric,value`. |
| `POST /admin/v1/caches/{c}/scrub` | Re-verify every pack of a cache now. |
| `GET /admin/v1/health` | Store, metadata and GC leader status, with the same 2 s probe as `/readyz`. |
| `POST /admin/v1/audiences/release` | The dispute route: `{"tenant", "issuer", "audience", "skip_reservation"}` takes an (issuer, audience) pair away from the tenant that holds it. 404 when no tenant holds the pair, 409 `holder_mismatch` when another tenant than `tenant` holds it, 409 `holder_active` when the holder is `active` (suspend it first). On success (204) the holder's issuer stops accepting the audience, a sign-in on the pair is cleared (its flow client ids go into the reservation for the holder), a flow client id on the pair is cleared (the flow uses the sign-in's client id again), and the pair stays reserved for 14 days for no tenant, or is free at once with `skip_reservation: true`. Every release is logged as an `audience_released` line with the operator token's id. |


### Tenant names

A new tenant's name is valid when all of these hold:

1. It is 1 to 64 characters.
2. Each character is an ASCII letter, an ASCII digit, a space, or one of `.` `,` `-` `_` `&` `'`.
3. The first character is a letter or a digit.
4. There are no two spaces in a row and no space at the end.

`Acme`, `Acme Inc.`, `Smith & Sons, Ltd.`, `O'Brien-Lee` and `acme_ci` pass; ` Acme`, `Acme  Inc`, `.acme`, `Müller GmbH`, `Acme (Canada)` and `acme/ci` do not. The rule is checked only when a tenant is created: `POST /admin/v1/tenants`, the admin CLI's `tenant create`, and `[tenancy] name` when `init` or a start has to create the single tenant. A tenant that exists keeps its name, however old, and is listed, read and served as before. Two tenants never share a name that differs only in ASCII case.

## Event sink

With `[notify] url` set (operations.md), the server posts what happened to that URL, for a
service such as the hosted app to send notices. A headless server without it writes no
event for the sink. Customer webhooks (below) work with or without it.

Each event is written to an outbox in the transaction of the change that raises it, so a
change that is refused or rolls back raises nothing. Every 5 s the GC leader posts the due
events, oldest first, at most 100 in one request:

```
POST <notify url>
Content-Type: application/json
User-Agent: oxabl-cache-server/<version>
Oxabl-Cache-Timestamp: <unix seconds>
Oxabl-Cache-Signature: v1=<hex HMAC-SHA256>

{"events": [{"id": "e_…", "kind": "…", "tenant": "t_…", "created_at": <unix seconds>,
             "data": {…}}]}
```

The signature is the HMAC-SHA256, in lowercase hex after `v1=`, keyed with the secret of
`[notify] secret_file` or `secret_env` (its UTF-8 bytes, without a final line break), over
the string `<Oxabl-Cache-Timestamp value>.<raw body>`: the timestamp's decimal digits, one
`.`, then the body bytes exactly as received. A receiver:
- computes the HMAC over the raw bytes before it parses them, and compares it in constant
  time; a request without both headers, or with another signature, is refused;
- refuses a timestamp more than 5 minutes from its own clock, so a captured request cannot
  be replayed later;
- answers 2xx once it has stored the batch; any other status, a redirect included, is a
  failure;
- deduplicates by `id`: delivery is at least once, and an event whose 2xx was lost is sent
  again, in a later batch.

A failed batch is tried again, each event after 5 s, then 10 s, doubling up to one hour.
The server never follows a redirect. An event not delivered within 3 days is dropped
(an `event_dropped` log line). A delivered event is kept for 7 days, then purged.

| `kind` | When | `data` |
| --- | --- | --- |
| `join_request.created` | A person files a join request (`POST /v1/caches/{cache}/join-requests`, 201). | `tenant`, `cache`, `request`, `principal` |
| `token.expiring` | An unrevoked API token is 14 days, and again 3 days, from its expiry. A token whose whole lifetime is shorter than a threshold skips it. Once per token and threshold. | `tenant`, `token` (the public id), `principal`, `expires_at`, `days` (14 or 3) |
| `quota.warning` | Live plus pending bytes reach 80% of a hard quota. | `tenant`, `cache` (`null` for the tenant's quota), `used_bytes`, `quota_bytes` |
| `quota.full` | Live plus pending bytes reach a hard quota. | as `quota.warning` |
| `tenant.suspended` | An operator suspends an active tenant (a repeated suspension raises none). | `tenant`, `suspended_at` |
| `admin.bound` | A principal becomes a tenant administrator: by an invitation, an administrator's grant, tenant creation with its first administrator, or the operator admins route (201 only). | `tenant`, `principal`, `via` (`invite` with `invite` and `invited_by`, `promotion` with `by`, `tenant_creation` or `operator` with `operator`, the operator token's id) |

Quotas are checked for each cache and, when it has one, for each tenant, at each GC run
(`[gc] interval`), as are token expiries. After `quota.warning` or `quota.full` for a
quota, no other notice of that quota is raised until its usage falls below 75%; a quota
that goes straight to full raises `quota.full` alone. Data holds ids and numbers only:
never a token, a secret, an ID token, an invitation, a descriptor or a name.

## Customer webhooks

A cache administrator adds webhooks to a cache (`…/v1/caches/{cache}/webhooks`, above). Each event of the cache that a webhook hears of becomes a delivery of its own, written to the same outbox as the event sink's events, in the transaction of the change that raises it. No `[notify]` section is needed. The GC leader posts due deliveries every 5 s, each webhook's oldest first:

```
POST <webhook url>
Content-Type: application/json
User-Agent: oxabl-cache-server/<version>
Oxabl-Cache-Timestamp: <unix seconds>
Oxabl-Cache-Signature: v1=<hex HMAC-SHA256>

{"events": [{"id": "e_…", "kind": "join_request.created", "created_at": <unix seconds>,
             "data": {"cache": "c_…", "request": "j_…", "label": "…"}}]}
```

The headers, the signed string and the receiver's checks are those of the event sink, with one difference: **the key is the webhook's own secret**, the one `POST …/webhooks` showed, as the UTF-8 bytes of its 64 hex characters. Each request carries exactly one event. Each delivery has its own `id`, kept across retries: the receiver deduplicates by it. The body names no tenant, and carries no token, ID token, descriptor or secret.

| `kind` | When | `data` |
| --- | --- | --- |
| `join_request.created` | A person files a join request for the cache. | `cache`, `request`, `label` (the person's label, as the join request list shows it) |
| `quota.warning` | The cache's live plus pending bytes reach 80% of its hard quota. | `cache`, `used_bytes`, `quota_bytes` |
| `quota.full` | The cache's live plus pending bytes reach its hard quota. | as `quota.warning` |

Quotas are checked at each GC run, as for the event sink, and a webhook hears of its own cache's quota only.

A delivery the receiver does not take (any status but 2xx, a redirect included, or no answer within 10 s) is a failure. Then:
- the delivery is tried again after 5 s, 10 s, doubling up to one hour, and is dropped when it is 3 days old;
- the webhook waits as long before its next attempt, and stops at its first failure in each round;
- a webhook that has failed for 3 days with no delivery between is disabled: its deliveries are dropped, it hears of nothing more, and `GET` shows `disabled_at`. `PATCH {"enabled": true}`, or deleting and adding it again, starts it afresh.

The server resolves the name itself, refuses it when any address it resolves to is private, loopback, link-local or a metadata address, and connects only to an address it checked. It never follows a redirect. Each webhook is posted to by its own task, with a 10 s limit for each request, so a slow or failing receiver delays only its own webhook. Delivery is at least once, and the order of deliveries is not guaranteed.

## Byte formats

All magics are 4 ASCII bytes followed by `u8 version = 1` and `u8 flags = 0`.

### `OXLQ` lookup request

| Field | Type |
| --- | --- |
| magic, version, flags | `OXLQ`, 1, bit0 records, bit1 urls |
| namespaces | `u8`: bit0 trusted, bit1 own personal |
| reserved | `u8` = 0 |
| count | `u32` ≤ 10,000 |
| lookup ids | `bytes32 × count` |

### `OXLR` lookup response

| Field | Type |
| --- | --- |
| magic, version, flags | `OXLR`, 1, echo of request flags |
| reserved | `u16` = 0 |
| pack_count | `u32` |
| packs | `pack_count × (bytes16 pack_id, str16 url, u64 expires_at)`. In plan mode (no bit0) `pack_count` is 0. In fetch mode without bit1, each url is empty and `expires_at` is 0 |
| hit_count | `u32` |
| hits | `hit_count × (u32 index, u8 ns)`, plus, with bit0, `(u32 pack_idx, u64 offset, u32 length, u16 record_len, record)` |
| dict_count | `u32`; 0 without bit0 |
| dictionaries | `dict_count × (bytes32 dict_id, u32 pack_idx, u64 offset, u32 length)` |

`index` refers to the request order. One id may hit in both namespaces. The client
tries `trusted` first, then `personal`.

In fetch mode (bit0), `dictionaries` lists every distinct live dictionary segment
named by a returned entry's `dict_id`, once each. Each dictionary's pack is in
`packs`, with its URL under bit1, exactly like an entry's pack. The server reads
`dict_id` from the `entries` row, which is plaintext metadata. The client trusts
nothing about the location: it verifies the dictionary segment's BLAKE3 against the
signed `dict_id` in the record it opened. A dictionary segment is readable by every
principal with `read` on the cache, whatever the namespace of the entry that names
it. Mark keeps a dictionary live while any entry names it. If one is ever absent
all the same, the entries that need it are misses.

### `OXCM` commit request

| Field | Type |
| --- | --- |
| magic, version, flags | `OXCM`, 1, 0 |
| ns | `u8`: 0 trusted, 1 personal |
| reserved | `u8` = 0 |
| pack_size | `u64` |
| seg_count | `u32` ≤ 2,000 |
| segments | `seg_count × (bytes32 segment_id, u64 offset, u32 length, u8 kind)`, with kind 0 `artifact` or 1 `dictionary`; kind 1 is allowed only when `ns` is 0 |
| entry_count | `u32` ≤ 2,000 |
| entries | `entry_count × (bytes32 lookup_id, u32 segment_idx, bytes32 dict_id or zero, u32 epoch, u16 record_len, record)` |

### `OXCA` commit response

`OXCA`, 1, 0, `u16` reserved, `u32 count`, then `count × u8` status.

### `OXPK` pack object

```
header   "OXPK" | u8 1 | u8 0 | u16 0 | bytes16 cache_id                      24 bytes
body     segment ‖ segment ‖ …                                              (each an OXSG)
footer   n × (bytes32 segment_id, u64 offset, u32 length)
trailer  u32 n | u64 footer_offset | bytes32 BLAKE3(footer) | "OXPF"         48 bytes
```

Offsets are absolute in the object. The server reads the footer to compact and
scrub, and checks it against the segment table committed for the pack.

### `OXSG` sealed segment

```
header   "OXSG" | u8 1 | u8 alg = 1 | u8 chunk_log2 = 16 | u8 0 | bytes32 salt | bytes32 K_commit   72 bytes
body     chunk_0 ‖ … ‖ chunk_last          chunk = AES-256-GCM(K_enc, nonce_i, AD, ≤ 64 KiB) ‖ tag16
         nonce_i = u88 i ‖ u8 (1 if last else 0);  AD = BLAKE3(header)
```

`alg = 1` means AES-256-GCM, BLAKE3 key derivation, 64 KiB STREAM. Plaintext:

```
"OXSP" | u8 1 | u8 codec (0 none, 1 zstd, 2 zstd with dictionary) | u64 compressed_len | compressed | zero padding to Padmé(length)
```

zstd frames are written with the content checksum flag set, and readers require it.

The decompressed stream is the concatenation of the files, in record order. Segment
id = `BLAKE3(header ‖ body)`.

### `OXER` sealed record

```
"OXER" | u8 1 | u8 alg = 1 | u16 0 | bytes32 salt | bytes32 K_commit | AES-256-GCM(K_enc, zero nonce, AD, plaintext) ‖ tag16
AD = "oxabl-cache v1 record" ‖ cache_id ‖ u32 epoch ‖ u8 ns_kind ‖ lookup_id
```

Plaintext `OXEP`:

| Field | Type |
| --- | --- |
| magic, version, flags | `OXEP`, 1, 0 |
| segment_id, segment_len | `bytes32`, `u32` |
| dict_id | `bytes32`, zero if none |
| plain_len | `u64` (sum of file sizes) |
| created_at, roster_version | `i64` unix seconds, `u64` |
| signer | `bytes32` Ed25519 public key |
| file_count | `u16` ≤ 16 |
| files | `file_count × (str16 path, u64 size)`; paths are unique within the set |
| signature | `bytes64`, Ed25519 over `"oxabl-cache v1 entry" ‖ cache_id ‖ u32 epoch ‖ u8 ns_kind ‖ lookup_id ‖ every preceding OXEP byte` |
| padding | zero bytes so the sealed record length is a multiple of 256; every byte must be zero |

### `OXRS` roster

| Field | Type |
| --- | --- |
| magic, version, flags | `OXRS`, 1, 0 |
| cache_id, roster_version, epoch | `bytes16`, `u64`, `u32` |
| member_count | `u16` ≤ 1,000 |
| members | `(str16 label, u8 role [0 owner, 1 ci, 2 developer, 3 reader], u8 n, n × bytes32 sign_key, u8 m, m × str16 age_recipient)` |
| keyring | `u32 len` and an age file (binary format) encrypting `CRK ‖ cache_id ‖ u32 epoch` to every recipient |
| sig_count | `u8`, 1 to 4 |
| signatures | `sig_count × (bytes32 owner key, bytes64 Ed25519)`, each over `"oxabl-cache v1 roster" ‖ every byte before sig_count` |

The server sees member labels and public keys. Labels are customer-chosen and need
not be names.

Clients also refuse a roster that breaks any of these rules:
- at least one member;
- at least one signing key and at least one age recipient per member;
- labels unique, signing keys unique and recipients unique, across the whole
  roster;
- every recipient an X25519 age recipient (`age1…`).

Among the signatures, those by unpinned keys and pinned ones that fail to verify are
ignored. At least one valid signature by a pinned owner key is required.

### `OXDP` dictionary pointer

`OXDP`, 1, 0, `bytes16 cache_id`, `u32 epoch`, `u64 version`, `bytes32 dict_segment_id`,
`bytes32 signer`, `bytes64` Ed25519 over `"oxabl-cache v1 dictionary" ‖ every
preceding byte`. Only `ci` or `owner` signers are accepted. The dictionary segment's
plaintext is the raw zstd dictionary with codec 0.

### `OXTL` sealed telemetry report

`OXTL`, 1, 0, `u32 epoch`, `bytes12 nonce`, then AES-256-GCM ciphertext and tag under
`BLAKE3.derive_key("oxabl-cache v1 telemetry", CRK_epoch)`, with the associated data
`"oxabl-cache v1 telemetry" ‖ bytes16 cache_id ‖ the 22 header bytes`. The nonce is random.

The plaintext is 58 bytes: `bytes16 report_id` (random; readers drop repeats), `u64 at`
(unix seconds, client clock), `u8 kind` (1 pull, 2 push), `u8 mode` (1 ci, 2 developer,
3 read-only), `u32 requested`, `u32 hits`, `u32 misses`, `u32 failed` (hits, misses and
failed together at most `requested`), `u64 bytes`, `u32 duration_ms`, `u32 rtt_ms` (0 when
unknown).

### Identity strings

A member identity is Bech32 with HRP `oxabl-cache-identity-` and payload
`u8 1 ‖ x25519_secret ‖ ed25519_seed`. A member public descriptor (for
`member add`) uses HRP `oxabl-cache-member-` and payload
`u8 1 ‖ ed25519_public ‖ x25519_public`.

The identity string is emitted in upper case (`OXABL-CACHE-IDENTITY-1…`), and the
member descriptor in lower case (`oxabl-cache-member-1…`). Parsers accept either in
upper or lower case (Bech32 forbids mixed case). The `x25519_public` field is a raw
32-byte key, so a descriptor of this version names an X25519 recipient only.
