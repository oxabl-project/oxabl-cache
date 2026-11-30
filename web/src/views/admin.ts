import { type Child, el, table } from "../lib/dom.ts";
import { formatInstant, formatRelative } from "../lib/format.ts";
import type { Grant } from "../lib/protocol.ts";
import type { Issuer, Policy, PrincipalGrant, Token, User } from "../lib/tenant.ts";
import { ownerKeyText } from "../lib/cache-toml.ts";

/** What a grant covers, as seen from one cache. */
function target(cache: string | null, here: string): string {
  if (cache === null) {
    return "every cache";
  }
  return cache === here ? "this cache" : cache;
}

export function touches(cache: string | null, here: string): boolean {
  return cache === null || cache === here;
}

function grantsText(grants: readonly Grant[], here: string): string {
  const visible = grants.filter((grant) => touches(grant.cache, here));
  if (visible.length === 0) {
    return "other caches only";
  }
  return visible
    .map((grant) => `${grant.scopes.join(", ")} on ${target(grant.cache, here)}`)
    .join("; ");
}

export function ownerKeysList(hexKeys: readonly string[]): HTMLElement {
  if (hexKeys.length === 0) {
    return el("p", { className: "notice" }, "No owner key is registered yet.");
  }
  return table(
    "Owner public keys",
    [
      { heading: "Public key", cell: (hex: string) => el("code", {}, ownerKeyText(hex)) },
      { heading: "Hex", cell: (hex: string) => el("code", {}, hex) },
    ],
    hexKeys,
  );
}

function expiry(token: Token, nowSeconds: number): Child {
  if (token.revokedAtSeconds !== null) {
    return `revoked ${formatInstant(token.revokedAtSeconds)}`;
  }
  const when = el(
    "time",
    { attributes: { datetime: new Date(token.expiresAtSeconds * 1000).toISOString() } },
    formatInstant(token.expiresAtSeconds),
  );
  const relative =
    token.expiresAtSeconds <= nowSeconds
      ? "expired"
      : formatRelative(token.expiresAtSeconds, nowSeconds);
  return el("span", {}, when, ` (${relative})`);
}

export function tokensTable(
  tokens: readonly Token[],
  here: string,
  nowSeconds: number,
): HTMLElement {
  const mine = tokens.filter((token) => token.grants.some((grant) => touches(grant.cache, here)));
  if (mine.length === 0) {
    return el("p", { className: "notice" }, "No token reaches this cache.");
  }
  return table(
    "Tokens",
    [
      { heading: "Name", cell: (token: Token) => token.name },
      { heading: "Id", cell: (token: Token) => el("code", {}, token.id) },
      { heading: "Principal", cell: (token: Token) => el("code", {}, token.principal) },
      { heading: "Grants", cell: (token: Token) => grantsText(token.grants, here) },
      { heading: "Expires", cell: (token: Token) => expiry(token, nowSeconds) },
    ],
    mine,
  );
}

export function usersTable(
  users: readonly User[],
  grants: readonly PrincipalGrant[],
  here: string,
): HTMLElement {
  if (users.length === 0) {
    return el("p", { className: "notice" }, "No user is registered.");
  }
  const access = (user: User): string => {
    const own = grants.filter((grant) => grant.principal === user.id && touches(grant.cache, here));
    return own.length === 0 ? "none" : own.map((grant) => grant.scopes.join(", ")).join("; ");
  };
  return table(
    "Users",
    [
      { heading: "Label", cell: (user: User) => (user.label === "" ? user.subject : user.label) },
      { heading: "Issuer", cell: (user: User) => user.issuer },
      { heading: "Subject", cell: (user: User) => el("code", {}, user.subject) },
      { heading: "Access here", cell: access },
      {
        heading: "Status",
        cell: (user: User) =>
          user.disabledAtSeconds === null
            ? "enabled"
            : `disabled ${formatInstant(user.disabledAtSeconds)}`,
      },
    ],
    users,
  );
}

export function grantsTable(
  grants: readonly PrincipalGrant[],
  users: readonly User[] | null,
  here: string,
): HTMLElement {
  const mine = grants.filter((grant) => touches(grant.cache, here));
  if (mine.length === 0) {
    return el("p", { className: "notice" }, "No principal holds a grant on this cache.");
  }
  const label = (principal: string): string =>
    users?.find((user) => user.id === principal)?.label ?? principal;
  return table(
    "Grants",
    [
      { heading: "Principal", cell: (grant: PrincipalGrant) => label(grant.principal) },
      { heading: "Covers", cell: (grant: PrincipalGrant) => target(grant.cache, here) },
      { heading: "Scopes", cell: (grant: PrincipalGrant) => grant.scopes.join(", ") },
    ],
    mine,
  );
}

export function issuersTable(issuers: readonly Issuer[]): HTMLElement {
  if (issuers.length === 0) {
    return el("p", { className: "notice" }, "No OIDC issuer is registered.");
  }
  return table(
    "OIDC issuers",
    [
      { heading: "Issuer", cell: (issuer: Issuer) => el("code", {}, issuer.issuer) },
      { heading: "Shape", cell: (issuer: Issuer) => issuer.shape },
      { heading: "Registered", cell: (issuer: Issuer) => formatInstant(issuer.createdAtSeconds) },
    ],
    issuers,
  );
}

export function policiesTable(policies: readonly Policy[], here: string): HTMLElement {
  const mine = policies.filter((policy) =>
    policy.grants.some((grant) => touches(grant.cache, here)),
  );
  if (mine.length === 0) {
    return el("p", { className: "notice" }, "No workload policy reaches this cache.");
  }
  return table(
    "OIDC policies",
    [
      { heading: "Name", cell: (policy: Policy) => policy.name },
      { heading: "Issuer", cell: (policy: Policy) => el("code", {}, policy.issuer) },
      { heading: "Matches claims", cell: (policy: Policy) => policy.claims.join(", ") },
      { heading: "Grants", cell: (policy: Policy) => grantsText(policy.grants, here) },
    ],
    mine,
  );
}
