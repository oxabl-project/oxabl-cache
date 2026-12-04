/**
 * Where a member's cache pages are: at the app's root in a self-hosted install, and under one
 * organization (`/orgs/{id}`) in the hosted service. No import, so the owner worker may use it.
 */

const ORGANIZATION_ID = /^o_[0-9a-hjkmnp-tv-z]{26}$/u;
const PLACE_BASE = /^(?:\/orgs\/o_[0-9a-hjkmnp-tv-z]{26})?$/u;

/** Whether `text` is an organization's public id. */
export function isOrganizationId(text: string): boolean {
    return ORGANIZATION_ID.test(text);
}

/** Whether `text` is a place's prefix: empty, or `/orgs/{id}`. */
export function isPlaceBase(text: string): boolean {
    return PLACE_BASE.test(text);
}

/** The prefix of an organization's member pages, or the root's (empty). */
export function placeBase(organizationId: string | null): string {
    return organizationId !== null && isOrganizationId(organizationId) ? `/orgs/${organizationId}` : '';
}
