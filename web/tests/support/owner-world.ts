import { readFileSync } from "node:fs";
import path from "node:path";
import {
  createOwner,
  initSync,
  joinNonce,
  newDescriptor,
  OwnerVault,
} from "../../src/wasm/oxabl_cache_web_crypto.js";
import { CACHE_MAIN, OTHER_CACHE, TENANT } from "./data.ts";
import { JOIN_ISSUER } from "./join-idp.ts";

/** A real owner, made by the same WebAssembly build the page runs. */
export interface TestOwner {
  readonly passphrase: string;
  readonly signingKey: string;
  /** The sealed vault, version 1 on the server. */
  readonly vault: Uint8Array;
  /** Roster version 1, signed by the owner. */
  readonly roster: Uint8Array;
}

const WASM = path.resolve(import.meta.dirname, "../../src/wasm/oxabl_cache_web_crypto_bg.wasm");

let loaded = false;
let cachedOwner: TestOwner | null = null;

function load(): void {
  if (!loaded) {
    initSync({ module: readFileSync(WASM) });
    loaded = true;
  }
}

/** One owner for every test of this process: sealing a vault costs about a second. */
export function testOwner(): TestOwner {
  load();
  if (cachedOwner === null) {
    const made = createOwner(TENANT, CACHE_MAIN, JOIN_ISSUER, "founder");
    cachedOwner = {
      passphrase: made.passphrase,
      signingKey: made.signingKey,
      vault: made.vault,
      roster: made.roster,
    };
    made.free();
  }
  return cachedOwner;
}

/** Opens a sealed vault in Node, to check what the page published. */
export function openVault(sealed: Uint8Array, passphrase: string): OwnerVault {
  load();
  return OwnerVault.open(sealed, passphrase);
}

/** A new device: its public descriptor and the nonce its sign-in must carry. */
export function newDevice(): { descriptor: string; nonce: string } {
  load();
  const descriptor = newDescriptor();
  return { descriptor, nonce: joinNonce(CACHE_MAIN, descriptor) };
}

/** The first roster of an owner nobody pinned: what a hostile server would swap in. */
export function strangerRoster(): Uint8Array {
  load();
  const made = createOwner(TENANT, CACHE_MAIN, JOIN_ISSUER, "mallory");
  const { roster } = made;
  made.free();
  return roster;
}

/** A sealed vault, and its passphrase, for another cache of the same tenant. */
export function otherCacheOwner(): TestOwner {
  load();
  const made = createOwner(TENANT, OTHER_CACHE, JOIN_ISSUER, "founder");
  const other = {
    passphrase: made.passphrase,
    signingKey: made.signingKey,
    vault: made.vault,
    roster: made.roster,
  };
  made.free();
  return other;
}

function asRecord(value: unknown): Record<string, unknown> {
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    return Object.fromEntries(Object.entries(value));
  }
  throw new TypeError("expected a JSON object");
}

export interface DescribedRoster {
  readonly version: number;
  readonly members: readonly { readonly label: string; readonly role: string }[];
}

/** What the owner's vault says about a roster: it throws unless the pinned key signed it. */
export function describeRoster(owner: TestOwner, roster: Uint8Array): DescribedRoster {
  const vault = openVault(owner.vault, owner.passphrase);
  const described = asRecord(JSON.parse(vault.verifyRoster(roster)));
  vault.free();
  const { version, members } = described;
  if (typeof version !== "number" || !Array.isArray(members)) {
    throw new TypeError("the roster description has the wrong shape");
  }
  return {
    version,
    members: members.map((member: unknown) => {
      const { label, role } = asRecord(member);
      if (typeof label !== "string" || typeof role !== "string") {
        throw new TypeError("a roster member has the wrong shape");
      }
      return { label, role };
    }),
  };
}

/** The high-water mark inside a sealed vault, opened with the owner's passphrase. */
export function highWaterOf(owner: TestOwner, sealed: Uint8Array): number {
  const vault = openVault(sealed, owner.passphrase);
  const { high_water: mark } = asRecord(JSON.parse(vault.summary()));
  vault.free();
  if (typeof mark !== "number") {
    throw new TypeError("the vault summary has no high-water mark");
  }
  return mark;
}
