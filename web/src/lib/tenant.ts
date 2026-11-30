import {
  arrayOf,
  asObject,
  type Decoder,
  type DecodeError,
  field,
  nullable,
  string,
  wholeNumber,
} from "./decode.ts";
import { cacheId, ownerKeyHex } from "./ids.ts";
import { decodeGrants, type Grant } from "./protocol.ts";
import { ok, type Result } from "./result.ts";

type Decoded<T> = Result<T, DecodeError>;

const stringList = arrayOf(string);

export interface AdminCache {
  readonly id: string;
  readonly displayName: string;
  readonly retentionDays: number;
  readonly hardBytes: number;
  readonly epoch: number;
  readonly rosterVersion: number;
  readonly liveBytes: number;
  readonly pendingBytes: number;
  readonly createdAtSeconds: number;
}

export interface Token {
  readonly id: string;
  readonly name: string;
  readonly principal: string;
  readonly createdAtSeconds: number;
  readonly expiresAtSeconds: number;
  readonly revokedAtSeconds: number | null;
  readonly grants: readonly Grant[];
}

export interface User {
  readonly id: string;
  readonly issuer: string;
  readonly subject: string;
  readonly label: string;
  readonly createdAtSeconds: number;
  readonly disabledAtSeconds: number | null;
}

export interface PrincipalGrant {
  readonly principal: string;
  readonly cache: string | null;
  readonly scopes: readonly string[];
}

export interface Issuer {
  readonly issuer: string;
  readonly shape: string;
  readonly createdAtSeconds: number;
}

export interface Policy {
  readonly name: string;
  readonly issuer: string;
  readonly claims: readonly string[];
  readonly grants: readonly Grant[];
  readonly createdAtSeconds: number;
}

function adminCacheOf(value: unknown, path: string): Decoded<AdminCache> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", cacheId, path);
  const displayName = field(source.value, "display_name", string, path);
  const retentionDays = field(source.value, "retention_days", wholeNumber, path);
  const hardBytes = field(source.value, "hard_bytes", wholeNumber, path);
  const epoch = field(source.value, "epoch", wholeNumber, path);
  const rosterVersion = field(source.value, "roster_version", wholeNumber, path);
  const liveBytes = field(source.value, "live_bytes", wholeNumber, path);
  const pendingBytes = field(source.value, "pending_bytes", wholeNumber, path);
  const createdAtSeconds = field(source.value, "created_at", wholeNumber, path);
  if (!id.ok) {
    return id;
  }
  if (!displayName.ok) {
    return displayName;
  }
  if (!retentionDays.ok) {
    return retentionDays;
  }
  if (!hardBytes.ok) {
    return hardBytes;
  }
  if (!epoch.ok) {
    return epoch;
  }
  if (!rosterVersion.ok) {
    return rosterVersion;
  }
  if (!liveBytes.ok) {
    return liveBytes;
  }
  if (!pendingBytes.ok) {
    return pendingBytes;
  }
  if (!createdAtSeconds.ok) {
    return createdAtSeconds;
  }
  return ok({
    id: id.value,
    displayName: displayName.value,
    retentionDays: retentionDays.value,
    hardBytes: hardBytes.value,
    epoch: epoch.value,
    rosterVersion: rosterVersion.value,
    liveBytes: liveBytes.value,
    pendingBytes: pendingBytes.value,
    createdAtSeconds: createdAtSeconds.value,
  });
}

function listIn<T>(key: string, item: Decoder<T>): Decoder<readonly T[]> {
  return (value, path) => {
    const source = asObject(value, path);
    if (!source.ok) {
      return source;
    }
    return field(source.value, key, arrayOf(item), path);
  };
}

export const decodeAdminCaches = listIn("caches", adminCacheOf);

function tokenOf(value: unknown, path: string): Decoded<Token> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", string, path);
  const name = field(source.value, "name", string, path);
  const principal = field(source.value, "principal", string, path);
  const createdAtSeconds = field(source.value, "created_at", wholeNumber, path);
  const expiresAtSeconds = field(source.value, "expires_at", wholeNumber, path);
  const revokedAtSeconds = field(source.value, "revoked_at", nullable(wholeNumber), path);
  const grants = field(source.value, "grants", decodeGrants, path);
  if (!id.ok) {
    return id;
  }
  if (!name.ok) {
    return name;
  }
  if (!principal.ok) {
    return principal;
  }
  if (!createdAtSeconds.ok) {
    return createdAtSeconds;
  }
  if (!expiresAtSeconds.ok) {
    return expiresAtSeconds;
  }
  if (!revokedAtSeconds.ok) {
    return revokedAtSeconds;
  }
  if (!grants.ok) {
    return grants;
  }
  return ok({
    id: id.value,
    name: name.value,
    principal: principal.value,
    createdAtSeconds: createdAtSeconds.value,
    expiresAtSeconds: expiresAtSeconds.value,
    revokedAtSeconds: revokedAtSeconds.value,
    grants: grants.value,
  });
}

export const decodeTokens = listIn("tokens", tokenOf);

function userOf(value: unknown, path: string): Decoded<User> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", string, path);
  const issuer = field(source.value, "issuer", string, path);
  const subject = field(source.value, "subject", string, path);
  const label = field(source.value, "label", string, path);
  const createdAtSeconds = field(source.value, "created_at", wholeNumber, path);
  const disabledAtSeconds = field(source.value, "disabled_at", nullable(wholeNumber), path);
  if (!id.ok) {
    return id;
  }
  if (!issuer.ok) {
    return issuer;
  }
  if (!subject.ok) {
    return subject;
  }
  if (!label.ok) {
    return label;
  }
  if (!createdAtSeconds.ok) {
    return createdAtSeconds;
  }
  if (!disabledAtSeconds.ok) {
    return disabledAtSeconds;
  }
  return ok({
    id: id.value,
    issuer: issuer.value,
    subject: subject.value,
    label: label.value,
    createdAtSeconds: createdAtSeconds.value,
    disabledAtSeconds: disabledAtSeconds.value,
  });
}

export const decodeUsers = listIn("users", userOf);

function principalGrantOf(value: unknown, path: string): Decoded<PrincipalGrant> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const principal = field(source.value, "principal", string, path);
  const cache = field(source.value, "cache", nullable(cacheId), path);
  const scopes = field(source.value, "scopes", stringList, path);
  if (!principal.ok) {
    return principal;
  }
  if (!cache.ok) {
    return cache;
  }
  if (!scopes.ok) {
    return scopes;
  }
  return ok({ principal: principal.value, cache: cache.value, scopes: scopes.value });
}

export const decodePrincipalGrants = listIn("grants", principalGrantOf);

function issuerOf(value: unknown, path: string): Decoded<Issuer> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const issuer = field(source.value, "issuer", string, path);
  const shape = field(source.value, "shape", string, path);
  const createdAtSeconds = field(source.value, "created_at", wholeNumber, path);
  if (!issuer.ok) {
    return issuer;
  }
  if (!shape.ok) {
    return shape;
  }
  if (!createdAtSeconds.ok) {
    return createdAtSeconds;
  }
  return ok({
    issuer: issuer.value,
    shape: shape.value,
    createdAtSeconds: createdAtSeconds.value,
  });
}

export const decodeIssuers = listIn("issuers", issuerOf);

function policyOf(value: unknown, path: string): Decoded<Policy> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const name = field(source.value, "name", string, path);
  const issuer = field(source.value, "issuer", string, path);
  const claims = field(source.value, "claims", stringList, path);
  const grants = field(source.value, "grants", decodeGrants, path);
  const createdAtSeconds = field(source.value, "created_at", wholeNumber, path);
  if (!name.ok) {
    return name;
  }
  if (!issuer.ok) {
    return issuer;
  }
  if (!claims.ok) {
    return claims;
  }
  if (!grants.ok) {
    return grants;
  }
  if (!createdAtSeconds.ok) {
    return createdAtSeconds;
  }
  return ok({
    name: name.value,
    issuer: issuer.value,
    claims: claims.value,
    grants: grants.value,
    createdAtSeconds: createdAtSeconds.value,
  });
}

export const decodePolicies = listIn("policies", policyOf);

export const decodeOwnerKeys = listIn("owner_keys", ownerKeyHex);
