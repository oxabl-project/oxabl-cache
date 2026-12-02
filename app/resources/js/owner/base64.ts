// Padded standard base64, as the owner routes carry rosters and vaults.

const CHUNK_BYTES = 0x8000;

export function base64Of(bytes: Uint8Array): string {
    let binary = '';
    for (let start = 0; start < bytes.length; start += CHUNK_BYTES) {
        binary += String.fromCharCode(...bytes.subarray(start, start + CHUNK_BYTES));
    }
    return btoa(binary);
}

/** The bytes of padded base64 text, or `null` when it is not that. */
export function bytesOfBase64(text: string): Uint8Array | null {
    try {
        const binary = atob(text);
        const bytes = new Uint8Array(binary.length);
        for (let index = 0; index < binary.length; index += 1) {
            bytes[index] = binary.charCodeAt(index);
        }
        return bytes;
    } catch {
        return null;
    }
}
