import { base64Of, bytesOfBase64 } from "./base64.ts";
import { type Api, type ApiFailure, nothing } from "./api.ts";
import { asObject, type Decoder, field, string, wholeNumber } from "./decode.ts";
import { VAULT_BYTES_MAX } from "./limits.ts";
import { err, ok, type Result } from "./result.ts";

/** The caller's sealed vault as the server keeps it. The server cannot open it. */
export interface StoredVault {
  readonly version: number;
  readonly sealed: Uint8Array;
}

const storedVault: Decoder<StoredVault> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const version = field(source.value, "version", wholeNumber, path);
  const text = field(source.value, "vault", string, path);
  if (!version.ok) {
    return version;
  }
  if (!text.ok) {
    return text;
  }
  const sealed = bytesOfBase64(text.value);
  if (sealed === null || sealed.length === 0 || sealed.length > VAULT_BYTES_MAX) {
    return err({ path: `${path}.vault`, expected: "a sealed vault of at most 64 KiB" });
  }
  return ok({ version: version.value, sealed });
};

function vaultPath(cacheId: string): string {
  return `/v1/caches/${cacheId}/vault`;
}

export async function getVault(
  api: Api,
  cacheId: string,
): Promise<Result<StoredVault, ApiFailure>> {
  return api.get(vaultPath(cacheId), storedVault);
}

/** Stores the next version of the vault. The server accepts only the stored version plus one. */
export async function putVault(
  api: Api,
  cacheId: string,
  next: StoredVault,
): Promise<Result<null, ApiFailure>> {
  return api.put(
    vaultPath(cacheId),
    { version: next.version, vault: base64Of(next.sealed) },
    nothing,
  );
}
