import { Button } from '@ui-sdk/react/button';
import { Checkbox, CheckboxIndicator } from '@ui-sdk/react/checkbox';
import { useState } from 'react';
import { usePlace } from './organization';

/** The CSRF token the app left in its `XSRF-TOKEN` cookie. */
function csrfToken(): string {
    const cookie = document.cookie.split('; ').find((entry) => entry.startsWith('XSRF-TOKEN='));
    return cookie === undefined ? '' : decodeURIComponent(cookie.slice('XSRF-TOKEN='.length));
}

/**
 * `location` resolved on this origin, or null when it is not a plain path of it. The URL parser drops
 * tabs and newlines, reads `\` as `/` and removes dot segments, so the resolved URL is checked and
 * that same URL is followed; a resolved path that starts with `//` is refused too.
 */
function ownUrl(location: string): URL | null {
    if (!location.startsWith('/')) {
        return null;
    }
    let url: URL;
    try {
        url = new URL(location, window.location.origin);
    } catch {
        return null;
    }
    return url.origin === window.location.origin && !url.pathname.startsWith('//') ? url : null;
}

/**
 * A tenant admin takes the owner's scopes on a cache with no roster: the app grants them and sends
 * the admin to sign in again, since a session keeps the grants it was opened with. A cache that
 * already holds owner keys, such as one made on the command line, needs the admin's word: the
 * server refuses until the second step says so.
 */
export default function TakeOwnerScopeButton({ cache, name }: { cache: string; name?: string }) {
    const { base } = usePlace();
    const [busy, setBusy] = useState(false);
    const [problem, setProblem] = useState<string | null>(null);
    const [warning, setWarning] = useState<string | null>(null);
    const [agreed, setAgreed] = useState(false);

    // A plain request, not an Inertia visit: a cache's page answers a visit with a full page load,
    // which would drop the warning and the checkbox. The app answers `{ location }` and the page
    // goes there, so a flashed notice is kept for that page: a followed redirect would use it up.
    const take = async (): Promise<void> => {
        setBusy(true);
        setProblem(null);
        try {
            const response = await fetch(`${base}/caches/${encodeURIComponent(cache)}/owner-scope`, {
                method: 'POST',
                redirect: 'error',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-XSRF-TOKEN': csrfToken(),
                },
                body: JSON.stringify({ confirm_foreign_keys: warning !== null && agreed }),
            });
            const body = (await response.json().catch(() => null)) as {
                location?: unknown;
                message?: unknown;
                errors?: Record<string, unknown>;
            } | null;
            if (response.ok && typeof body?.location === 'string') {
                const url = ownUrl(body.location);
                if (url === null) {
                    setProblem('The app named an address outside itself. It was not followed.');
                    return;
                }
                window.location.assign(url.href);
                return;
            }
            if (response.status === 401 && typeof body?.message === 'string') {
                setProblem(body.message);
                return;
            }
            const confirm = body?.errors?.['confirm'];
            const first = Object.values(body?.errors ?? {})[0];
            const text = (value: unknown): string | null =>
                typeof value === 'string'
                    ? value
                    : Array.isArray(value) && typeof value[0] === 'string'
                      ? value[0]
                      : null;
            if (text(confirm) !== null) {
                setWarning(text(confirm));
            } else {
                setProblem(text(first) ?? "The owner's scopes could not be taken.");
            }
        } catch {
            setProblem("The owner's scopes could not be taken: the app did not answer.");
        } finally {
            setBusy(false);
        }
    };

    return (
        <div className="flex flex-col items-start gap-3" data-state={warning === null ? 'take' : 'confirm'}>
            {warning !== null && (
                <>
                    <p className="notice error" role="alert" data-testid="owner-keys-warning">
                        {warning}
                    </p>
                    <label className="flex items-center gap-3">
                        <Checkbox
                            checked={agreed}
                            disabled={busy}
                            onCheckedChange={(checked) => setAgreed(checked === true)}
                        >
                            <CheckboxIndicator aria-hidden="true" />
                        </Checkbox>
                        I know the cache's owner may be publishing it
                    </label>
                </>
            )}
            {problem !== null && (
                <p className="notice error" role="alert">
                    {problem}
                </p>
            )}
            <Button
                data-variant="solid"
                disabled={busy || (warning !== null && !agreed)}
                aria-label={name === undefined ? undefined : `Take the owner's scopes on ${name}`}
                onClick={() => void take()}
            >
                Take the owner's scopes
            </Button>
        </div>
    );
}
