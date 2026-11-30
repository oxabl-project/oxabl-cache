import { assert } from "./assert.ts";

const OWNER_KEY_BYTES = 32;
const FIRST_ROSTER_VERSION = 1;

export interface CacheTomlInput {
  readonly server: string;
  readonly tenant: string;
  readonly cache: string;
  readonly ownerKeysHex: readonly string[];
  readonly rosterVersion: number;
  /** The sign-in issuer and client, when the server has sign-in set up. */
  readonly login: { readonly issuer: string; readonly clientId: string } | null;
}

/** The `owner_keys` spelling of a public key: `ed25519:` and unpadded standard base64. */
export function ownerKeyText(hex: string): string {
  assert(/^[0-9a-f]{64}$/u.test(hex), "an owner key is 64 lowercase hex characters");
  let binary = "";
  for (let index = 0; index < OWNER_KEY_BYTES; index += 1) {
    binary += String.fromCodePoint(Number.parseInt(hex.slice(index * 2, index * 2 + 2), 16));
  }
  return `ed25519:${btoa(binary).replaceAll("=", "")}`;
}

function tomlString(text: string): string {
  return `"${text.replaceAll("\\", "\\\\").replaceAll('"', '\\"')}"`;
}

/**
 * The `.oxabl/cache.toml` of a cache. A cache with no roster yet pins version 1, which is the
 * version the first roster has. The `[login]` table follows the five keys when `login` is set.
 */
export function renderCacheToml(input: CacheTomlInput): string {
  assert(input.ownerKeysHex.length > 0, "cache.toml needs at least one owner key");
  const keys = input.ownerKeysHex.map((hex) => tomlString(ownerKeyText(hex))).join(", ");
  const lines = [
    `server = ${tomlString(input.server)}`,
    `tenant = ${tomlString(input.tenant)}`,
    `cache = ${tomlString(input.cache)}`,
    `owner_keys = [${keys}]`,
    `min_roster_version = ${String(Math.max(input.rosterVersion, FIRST_ROSTER_VERSION))}`,
  ];
  if (input.login !== null) {
    lines.push(
      "",
      "[login]",
      `issuer = ${tomlString(input.login.issuer)}`,
      `client_id = ${tomlString(input.login.clientId)}`,
    );
  }
  lines.push("");
  return lines.join("\n");
}
