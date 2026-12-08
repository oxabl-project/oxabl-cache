import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { usePlace } from './organization';

/**
 * A tenant admin takes the owner's scopes on a cache with no roster: the app grants them and sends
 * the admin to sign in again, since a session keeps the grants it was opened with.
 */
export default function TakeOwnerScopeButton({ cache, name }: { cache: string; name?: string }) {
    const { base } = usePlace();
    const [busy, setBusy] = useState(false);

    return (
        <Button
            data-variant="solid"
            disabled={busy}
            aria-label={name === undefined ? undefined : `Take the owner's scopes on ${name}`}
            onClick={() => {
                setBusy(true);
                router.post(`${base}/caches/${encodeURIComponent(cache)}/owner-scope`, undefined, {
                    onFinish: () => setBusy(false),
                });
            }}
        >
            Take the owner's scopes
        </Button>
    );
}
