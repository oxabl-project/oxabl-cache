import { matching } from "./decode.ts";

const BASE32 = "[0-9a-hjkmnp-tv-z]{26}";

export const tenantId = matching(
  new RegExp(`^t_${BASE32}$`, "u"),
  "a tenant id (t_ and 26 characters)",
);
export const cacheId = matching(
  new RegExp(`^c_${BASE32}$`, "u"),
  "a cache id (c_ and 26 characters)",
);
export const ownerKeyHex = matching(/^[0-9a-f]{64}$/u, "64 lowercase hex characters");

export function isTenantId(text: string): boolean {
  return tenantId(text, "$").ok;
}

export function isCacheId(text: string): boolean {
  return cacheId(text, "$").ok;
}
