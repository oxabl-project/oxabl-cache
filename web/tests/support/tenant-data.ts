import {
  CACHE_MAIN,
  type Grant,
  OTHER_CACHE,
  OWNER_KEY_HEX,
  PRINCIPAL,
  SECOND_OWNER_KEY_HEX,
} from "./data.ts";

const DAY_SECONDS = 86_400;
export const HARD_BYTES = 21_474_836_480;
export const LIVE_BYTES = 5_368_709_120;
const CREATED_AT = 1_790_000_000;
const MAIN_GRANT: Grant = { cache: CACHE_MAIN, scopes: ["read", "write:trusted"] };

export function quota(live: number, pending = 0): Record<string, number> {
  return {
    hard_bytes: HARD_BYTES,
    live_bytes: live,
    pending_bytes: pending,
    stored_bytes: live + 1_048_576,
    reclaimable_bytes: 1_048_576,
  };
}

function tokens(now: number): unknown {
  const token = (id: string, name: string, expiresAt: number, grant: Grant): unknown => ({
    id,
    name,
    principal: `p_${name}`,
    created_at: now - 90 * DAY_SECONDS,
    expires_at: expiresAt,
    revoked_at: null,
    grants: [grant],
  });
  return {
    tokens: [
      token("oxc_main", "ci-main", now + 5 * DAY_SECONDS + 3_600, MAIN_GRANT),
      token("oxc_old", "ci-old", now - 3_600, MAIN_GRANT),
      token("oxc_other", "other-cache-token", now + DAY_SECONDS, {
        cache: OTHER_CACHE,
        scopes: ["read"],
      }),
    ],
  };
}

function identityEntries(state: { issuers: readonly string[] }): [string, unknown][] {
  return [
    [
      "/v1/tenant/oidc/issuers",
      {
        issuers: state.issuers.map((issuer) => ({
          issuer,
          shape: issuer.includes("actions") ? "github" : "custom",
          created_at: CREATED_AT,
        })),
      },
    ],
    [
      "/v1/tenant/oidc/policies",
      {
        policies: [
          {
            id: "pol_1",
            name: "main-branch",
            issuer: "https://token.actions.example.test",
            claims: ["repository_id", "ref"],
            grants: [MAIN_GRANT],
            created_at: CREATED_AT,
          },
        ],
      },
    ],
  ];
}

/** The body of a tenant-administration route, or `undefined` when the fake has no such route. */
export function tenantData(
  path: string,
  state: { rosterVersion: number; issuers: readonly string[] },
  now: number,
): unknown {
  const { rosterVersion } = state;
  const routes = new Map<string, unknown>([
    [
      "/v1/tenant/caches",
      {
        caches: [
          {
            id: CACHE_MAIN,
            display_name: "Monorepo main",
            retention_days: 30,
            hard_bytes: HARD_BYTES,
            epoch: 3,
            roster_version: rosterVersion,
            live_bytes: LIVE_BYTES,
            pending_bytes: 0,
            created_at: CREATED_AT,
          },
        ],
      },
    ],
    [
      `/v1/tenant/caches/${CACHE_MAIN}/owner-keys`,
      { owner_keys: [OWNER_KEY_HEX, SECOND_OWNER_KEY_HEX] },
    ],
    ["/v1/tenant/tokens", tokens(now)],
    [
      "/v1/tenant/users",
      {
        users: [
          {
            id: PRINCIPAL,
            issuer: "https://idp.example.test/realms/acme",
            subject: "user-1",
            label: "ada",
            created_at: CREATED_AT,
            disabled_at: null,
          },
        ],
      },
    ],
    [
      "/v1/tenant/grants",
      { grants: [{ principal: PRINCIPAL, cache: CACHE_MAIN, scopes: ["read", "cache:admin"] }] },
    ],
  ]);
  for (const [route, data] of identityEntries(state)) {
    routes.set(route, data);
  }
  return routes.get(path);
}
