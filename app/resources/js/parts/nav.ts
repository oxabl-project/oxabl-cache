import { router } from '@inertiajs/react';

export interface NavLink {
    readonly href: string;
    readonly label: string;
}

/**
 * What the primary navigation offers: the caches to a member who holds a cache session, the account
 * page to an account of the hosted service, and no links to a guest.
 */
export function navLinks(signedIn: boolean, account = false): readonly NavLink[] {
    return [
        ...(signedIn ? [{ href: '/caches', label: 'caches' }] : []),
        ...(account ? [{ href: '/account', label: 'account' }] : []),
    ];
}

export function signOut(): void {
    router.delete('/session');
}
