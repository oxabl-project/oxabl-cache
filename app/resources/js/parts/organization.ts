import { usePage } from '@inertiajs/react';
import { placeBase } from '../place';

export type Role = 'owner' | 'admin' | 'billing' | 'member';

/** The organization of an `/orgs/{org}` page, which the app shares with every page there. */
export interface OrganizationProp {
    id: string;
    name: string;
    role: Role;
    has_tenant: boolean;
    /** Its owner deleted it: only its home, members and audit log stay open until the teardown. */
    deleting: boolean;
    /** The bar links the tenant's sign-in settings: an owner or admin of an organization with a tenant. */
    sign_in_settings: boolean;
}

function organizationOf(value: unknown): OrganizationProp | null {
    if (typeof value !== 'object' || value === null) {
        return null;
    }
    const {
        id,
        name,
        role,
        has_tenant: hasTenant,
        deleting,
        sign_in_settings: signInSettings,
    } = value as Record<string, unknown>;
    const known = role === 'owner' || role === 'admin' || role === 'billing' || role === 'member';
    return typeof id === 'string' &&
        typeof name === 'string' &&
        known &&
        typeof hasTenant === 'boolean' &&
        typeof deleting === 'boolean'
        ? { id, name, role, has_tenant: hasTenant, deleting, sign_in_settings: signInSettings === true }
        : null;
}

/** The page's organization, if any, and the prefix of its member pages (empty self-hosted). */
export function usePlace(): { organization: OrganizationProp | null; base: string } {
    const organization = organizationOf(usePage().props['org']);
    return { organization, base: placeBase(organization?.id ?? null) };
}

export const ROLE_LABELS: Readonly<Record<Role, string>> = {
    owner: 'Owner',
    admin: 'Admin',
    billing: 'Billing',
    member: 'Member',
};

/** What the app's roles mean. They grant nothing on the cache server. */
export const ROLES_GRANT_NOTHING_ON_THE_CACHE_SERVER =
    "These roles are this service's only. They grant nothing on the cache server: who may read, write or administer a cache is set by the organization's identity provider and the tenant's access policies.";
