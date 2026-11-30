export const TENANT = "t_2h8k4m6p9q1r3s5t7v0w2x4y6z";
export const CACHE_MAIN = "c_6v2k9q3m8x1r4t7w0y5z2b8n4d";
export const CACHE_DOCS = "c_0a3b5c7d9e1f2g4h6j8k0m2n4p";
export const OTHER_CACHE = "c_1b4c6d8e0f2g3h5j7k9m1n3p5q";
export const OWNER_KEY_HEX = "255e544b0f1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f708192a3b4c5d6e7f80910";
export const SECOND_OWNER_KEY_HEX =
  "accd3d03aa11bb22cc33dd44ee55ff6600112233445566778899aabbccddeeff";
export const PRINCIPAL = "p_user_1";

export interface Grant {
  readonly cache: string | null;
  readonly scopes: readonly string[];
}

export function ownerKeyText(hex: string): string {
  return `ed25519:${Buffer.from(hex, "hex").toString("base64").replaceAll("=", "")}`;
}
