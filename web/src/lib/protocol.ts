import {
  arrayOf,
  asObject,
  boolean,
  type Decoder,
  type DecodeError,
  field,
  nullable,
  string,
  wholeNumber,
} from "./decode.ts";
import { cacheId, tenantId } from "./ids.ts";
import { GRANTS_MAX } from "./limits.ts";
import { err, ok, type Result } from "./result.ts";

export interface Quota {
  readonly hardBytes: number;
  readonly liveBytes: number;
  readonly pendingBytes: number;
  readonly storedBytes: number;
  readonly reclaimableBytes: number;
}

export interface Grant {
  readonly cache: string | null;
  readonly scopes: readonly string[];
}

export interface CacheSummary {
  readonly id: string;
  readonly displayName: string;
  readonly scopes: readonly string[];
  readonly epoch: number;
  readonly rosterVersion: number;
  readonly quota: Quota;
}

export interface Me {
  readonly tenant: string;
  readonly principal: string;
  readonly tenantAdmin: boolean;
  readonly caches: readonly CacheSummary[];
}

export interface CacheInfo {
  readonly id: string;
  readonly displayName: string;
  readonly epoch: number;
  readonly rosterVersion: number;
  readonly dictionaryVersion: number;
  readonly storeKind: string;
  readonly quota: Quota;
}

export interface LoginConfig {
  readonly tenant: string;
  readonly issuer: string;
  readonly clientId: string;
  readonly scopes: readonly string[];
}

export interface Exchange {
  readonly token: string;
  readonly expiresAtSeconds: number;
  readonly grants: readonly Grant[];
}

type Decoded<T> = Result<T, DecodeError>;

function quotaOf(value: unknown, path: string): Decoded<Quota> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const hardBytes = field(source.value, "hard_bytes", wholeNumber, path);
  const liveBytes = field(source.value, "live_bytes", wholeNumber, path);
  const pendingBytes = field(source.value, "pending_bytes", wholeNumber, path);
  const storedBytes = field(source.value, "stored_bytes", wholeNumber, path);
  const reclaimableBytes = field(source.value, "reclaimable_bytes", wholeNumber, path);
  if (!hardBytes.ok) {
    return hardBytes;
  }
  if (!liveBytes.ok) {
    return liveBytes;
  }
  if (!pendingBytes.ok) {
    return pendingBytes;
  }
  if (!storedBytes.ok) {
    return storedBytes;
  }
  if (!reclaimableBytes.ok) {
    return reclaimableBytes;
  }
  return ok({
    hardBytes: hardBytes.value,
    liveBytes: liveBytes.value,
    pendingBytes: pendingBytes.value,
    storedBytes: storedBytes.value,
    reclaimableBytes: reclaimableBytes.value,
  });
}

const stringList = arrayOf(string);

function grantOf(value: unknown, path: string): Decoded<Grant> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const cache = field(source.value, "cache", nullable(cacheId), path);
  const scopes = field(source.value, "scopes", stringList, path);
  if (!cache.ok) {
    return cache;
  }
  if (!scopes.ok) {
    return scopes;
  }
  return ok({ cache: cache.value, scopes: scopes.value });
}

const grantList = arrayOf(grantOf);

export function decodeGrants(value: unknown, path: string): Decoded<readonly Grant[]> {
  const grants = grantList(value, path);
  if (grants.ok && grants.value.length > GRANTS_MAX) {
    return err({ path, expected: `at most ${String(GRANTS_MAX)} grants` });
  }
  return grants;
}

function cacheSummaryOf(value: unknown, path: string): Decoded<CacheSummary> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", cacheId, path);
  const displayName = field(source.value, "display_name", string, path);
  const scopes = field(source.value, "scopes", stringList, path);
  const epoch = field(source.value, "epoch", wholeNumber, path);
  const rosterVersion = field(source.value, "roster_version", wholeNumber, path);
  const quota = field(source.value, "quota", quotaOf, path);
  if (!id.ok) {
    return id;
  }
  if (!displayName.ok) {
    return displayName;
  }
  if (!scopes.ok) {
    return scopes;
  }
  if (!epoch.ok) {
    return epoch;
  }
  if (!rosterVersion.ok) {
    return rosterVersion;
  }
  if (!quota.ok) {
    return quota;
  }
  return ok({
    id: id.value,
    displayName: displayName.value,
    scopes: scopes.value,
    epoch: epoch.value,
    rosterVersion: rosterVersion.value,
    quota: quota.value,
  });
}

export const decodeMe: Decoder<Me> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const tenant = field(source.value, "tenant", tenantId, path);
  const principal = field(source.value, "principal", string, path);
  const tenantAdmin = field(source.value, "tenant_admin", boolean, path);
  const caches = field(source.value, "caches", arrayOf(cacheSummaryOf), path);
  if (!tenant.ok) {
    return tenant;
  }
  if (!principal.ok) {
    return principal;
  }
  if (!tenantAdmin.ok) {
    return tenantAdmin;
  }
  if (!caches.ok) {
    return caches;
  }
  return ok({
    tenant: tenant.value,
    principal: principal.value,
    tenantAdmin: tenantAdmin.value,
    caches: caches.value,
  });
};

export const decodeCacheInfo: Decoder<CacheInfo> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", cacheId, path);
  const displayName = field(source.value, "display_name", string, path);
  const epoch = field(source.value, "epoch", wholeNumber, path);
  const rosterVersion = field(source.value, "roster_version", wholeNumber, path);
  const dictionaryVersion = field(source.value, "dictionary_version", wholeNumber, path);
  const store = field(source.value, "store", asObject, path);
  const quota = field(source.value, "quota", quotaOf, path);
  if (!id.ok) {
    return id;
  }
  if (!displayName.ok) {
    return displayName;
  }
  if (!epoch.ok) {
    return epoch;
  }
  if (!rosterVersion.ok) {
    return rosterVersion;
  }
  if (!dictionaryVersion.ok) {
    return dictionaryVersion;
  }
  if (!store.ok) {
    return store;
  }
  if (!quota.ok) {
    return quota;
  }
  const storeKind = field(store.value, "kind", string, `${path}.store`);
  if (!storeKind.ok) {
    return storeKind;
  }
  return ok({
    id: id.value,
    displayName: displayName.value,
    epoch: epoch.value,
    rosterVersion: rosterVersion.value,
    dictionaryVersion: dictionaryVersion.value,
    storeKind: storeKind.value,
    quota: quota.value,
  });
};

export const decodeLoginConfig: Decoder<LoginConfig> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const tenant = field(source.value, "tenant", tenantId, path);
  const issuer = field(source.value, "issuer", string, path);
  const clientId = field(source.value, "client_id", string, path);
  const scopes = field(source.value, "scopes", stringList, path);
  if (!tenant.ok) {
    return tenant;
  }
  if (!issuer.ok) {
    return issuer;
  }
  if (!clientId.ok) {
    return clientId;
  }
  if (!scopes.ok) {
    return scopes;
  }
  return ok({
    tenant: tenant.value,
    issuer: issuer.value,
    clientId: clientId.value,
    scopes: scopes.value,
  });
};

export const decodeExchange: Decoder<Exchange> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const token = field(source.value, "token", string, path);
  const expiresAtSeconds = field(source.value, "expires_at", wholeNumber, path);
  const grants = field(source.value, "grants", decodeGrants, path);
  if (!token.ok) {
    return token;
  }
  if (!expiresAtSeconds.ok) {
    return expiresAtSeconds;
  }
  if (!grants.ok) {
    return grants;
  }
  return ok({
    token: token.value,
    expiresAtSeconds: expiresAtSeconds.value,
    grants: grants.value,
  });
};
