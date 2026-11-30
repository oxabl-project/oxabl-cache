/** Standard base64 with padding, as the vault route carries bytes. */
export function base64Of(bytes: Uint8Array): string {
  return btoa(Array.from(bytes, (byte) => String.fromCodePoint(byte)).join(""));
}

/** Decodes standard padded base64; any other text gives `null`. */
export function bytesOfBase64(text: string): Uint8Array | null {
  if (!/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/u.test(text)) {
    return null;
  }
  return Uint8Array.from(atob(text), (character) => character.codePointAt(0) ?? 0);
}
