import { router } from '@inertiajs/react';

export interface NavLink {
    readonly href: string;
    readonly label: string;
}

/** What the primary navigation offers: a guest has the sign-in page and no links. */
export function navLinks(signedIn: boolean): readonly NavLink[] {
    return signedIn ? [{ href: '/caches', label: 'caches' }] : [];
}

export function signOut(): void {
    router.delete('/session');
}
