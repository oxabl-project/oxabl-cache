/**
 * The address of a held write as the browser resolves it, when that is a path of this origin; null
 * otherwise. The browser's own parser decides (`/\host`, a tab inside `//`, `/.//host` all resolve
 * to another place than they look), so the check reads its result, not the text.
 */
export function sameOriginPath(url: string, origin: string): string | null {
    if (!url.startsWith('/')) {
        return null;
    }
    let resolved: URL;
    try {
        resolved = new URL(url, origin);
    } catch {
        return null;
    }
    if (resolved.origin !== new URL(origin).origin || resolved.pathname.startsWith('//')) {
        return null;
    }
    return `${resolved.pathname}${resolved.search}`;
}
