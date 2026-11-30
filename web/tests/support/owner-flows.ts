import type { Page } from "@playwright/test";
import { CACHE_MAIN } from "./data.ts";
import { signIn } from "./flows.ts";
import type { World } from "./site.ts";
import { newDevice, type TestOwner, testOwner } from "./owner-world.ts";

const OVERSIZED_CHARS = 1_100_000;

export type RequestKind = "good" | "wrong-key" | "wrong-nonce" | "oversized";

/** Makes the caller a cache owner whose vault and roster the fake server already holds. */
export function seedOwner(world: World): TestOwner {
  const owner = testOwner();
  world.api.state.cacheAdmin = true;
  world.api.state.roster = Buffer.from(owner.roster);
  world.api.state.rosterVersion = 1;
  world.api.state.vault = { version: 1, bytes: Buffer.from(owner.vault) };
  return owner;
}

/**
 * Files a join request whose ID token is signed by the issuer and bound to a new device, or
 * wrong in one way. Returns the request's id.
 */
export function addJoinRequest(world: World, label: string, kind: RequestKind = "good"): string {
  const device = newDevice();
  const other = newDevice();
  const claims = { nonce: kind === "wrong-nonce" ? other.nonce : device.nonce };
  const key = kind === "wrong-key" ? world.joinIdp.strangerKey() : undefined;
  const id = `j_${String(world.api.state.joinRequests.length).padStart(26, "0")}`;
  world.api.state.joinRequests.push({
    id,
    label,
    descriptor: device.descriptor,
    idToken: kind === "oversized" ? "x".repeat(OVERSIZED_CHARS) : world.joinIdp.token(claims, key),
    createdAt: Math.floor(Date.now() / 1000) - 60,
  });
  return id;
}

/** Signs in and opens the cache page, the way an owner does. */
export async function openCache(page: Page, world: World): Promise<void> {
  await signIn(page, world);
  await page.getByRole("link", { name: "Monorepo main" }).click();
  await page.waitForURL(`${world.origin}/app/cache/?id=${CACHE_MAIN}`);
}

export async function unlock(page: Page, passphrase: string): Promise<void> {
  await page.getByLabel("Vault passphrase").fill(passphrase);
  await page.getByRole("button", { name: "Unlock" }).click();
}

/** The changes the page asked of one cache's routes, in order: `METHOD path`. */
export function cacheChanges(world: World): string[] {
  return world.api.requests
    .filter((request) => request.method !== "GET" && request.url.startsWith("/v1/caches/"))
    .map((request) => `${request.method} ${request.url}`);
}

export function rosterPath(): string {
  return `/v1/caches/${CACHE_MAIN}/roster`;
}

export function statePath(id: string): string {
  return `/v1/caches/${CACHE_MAIN}/join-requests/${id}/state`;
}

export function vaultPath(): string {
  return `/v1/caches/${CACHE_MAIN}/vault`;
}
