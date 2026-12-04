import { router } from '@inertiajs/react';

export interface NavLink {
    readonly href: string;
    readonly label: string;
}

/**
 * What the primary navigation offers: the caches to a member who holds a cache session here, and
 * to an account of the hosted service its organizations and its account page. A guest gets no
 * link. `base` is where the member's pages are: empty self-hosted, `/orgs/{id}` in an
 * organization.
 */
export function navLinks(signedIn: boolean, account = false, base = ''): readonly NavLink[] {
    return [
        ...(account ? [{ href: '/orgs', label: 'organizations' }] : []),
        ...(signedIn ? [{ href: `${base}/caches`, label: 'caches' }] : []),
        ...(account ? [{ href: '/account', label: 'account' }] : []),
    ];
}

/** Signs out of the cache session of this place only. */
export function signOut(base = ''): void {
    router.delete(`${base}/session`);
}
