import { ISSUER_DOCUMENT_BYTES_MAX, REQUEST_TIMEOUT_MS } from "./limits.ts";
import { asObject, field, parseJson, string } from "./decode.ts";
import { err, ok, type Result } from "./result.ts";

const UNREADABLE = "The issuer's documents could not be read.";

async function fetchDocument(address: string): Promise<Result<Uint8Array, string>> {
  try {
    const response = await fetch(address, {
      method: "GET",
      headers: { accept: "application/json" },
      cache: "no-store",
      credentials: "omit",
      redirect: "error",
      referrerPolicy: "no-referrer",
      signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
    });
    if (!response.ok) {
      return err(UNREADABLE);
    }
    const body = new Uint8Array(await response.arrayBuffer());
    return body.length > ISSUER_DOCUMENT_BYTES_MAX
      ? err("An issuer document is too large.")
      : ok(body);
  } catch {
    return err(UNREADABLE);
  }
}

function withoutTrailingSlash(address: string): string {
  return address.endsWith("/") ? address.slice(0, -1) : address;
}

function httpsAddress(text: string): string | null {
  try {
    const parsed = new URL(text);
    return parsed.protocol === "https:" ? parsed.href : null;
  } catch {
    return null;
  }
}

/**
 * Reads the signing keys of `issuer`, which the owner's vault pins. The discovery document must
 * name that same issuer and point to an https key set. The cache server names nothing here.
 */
export async function fetchIssuerKeys(issuer: string): Promise<Result<Uint8Array, string>> {
  const pinned = withoutTrailingSlash(issuer);
  if (httpsAddress(pinned) === null) {
    return err("The vault pins an issuer that is not an https address.");
  }
  const discovery = await fetchDocument(`${pinned}/.well-known/openid-configuration`);
  if (!discovery.ok) {
    return discovery;
  }
  const json = parseJson(new TextDecoder().decode(discovery.value));
  const source = json.ok ? asObject(json.value, "$") : json;
  const named = source.ok ? field(source.value, "issuer", string, "$") : source;
  const keysAddress = source.ok ? field(source.value, "jwks_uri", string, "$") : source;
  if (!named.ok || !keysAddress.ok) {
    return err("The issuer's discovery document is not valid.");
  }
  if (withoutTrailingSlash(named.value) !== pinned) {
    return err("The discovery document names another issuer than the vault pins.");
  }
  const keys = httpsAddress(keysAddress.value);
  return keys === null ? err("The issuer's key address is not https.") : fetchDocument(keys);
}
