import type { Page } from '@playwright/test';
import type { RunningApp } from './app';
import { signIn } from './flows';
import type { World } from './world';

export interface MemberGrant {
    /** A cache id, or `null` for every cache. */
    readonly cache: string | null;
    readonly scopes: readonly string[];
}

let counter = 0;

/** A subject no other test has signed in as: the world's members persist for its worker. */
export function newSubject(): string {
    counter += 1;
    return `member-${String(process.pid)}-${String(counter)}`;
}

/**
 * Signs in as a new member that holds `grants` besides what the world's access policy gives. A
 * session keeps the grants it was issued with, so the member signs in once to exist, is granted
 * the scopes, and signs in again. `clientId` is the tenant's client id when a test changed it.
 */
export async function signInWith(
    page: Page,
    app: RunningApp,
    world: World,
    grants: readonly MemberGrant[],
    clientId?: string,
): Promise<string> {
    const subject = newSubject();
    await world.idp.signInWith('echo', subject, clientId);
    await signIn(page, app, world);
    for (const grant of grants) {
        await world.grant(subject, grant.cache, grant.scopes);
    }
    await page.context().clearCookies();
    await world.idp.signInWith('echo', subject, clientId);
    await signIn(page, app, world);

    return subject;
}

/** The `owner_keys` spelling of a public key: `ed25519:` and unpadded standard base64. */
export function ownerKeyText(hex: string): string {
    return `ed25519:${Buffer.from(hex, 'hex').toString('base64').replace(/=+$/u, '')}`;
}
