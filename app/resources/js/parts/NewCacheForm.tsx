import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { useState } from 'react';
import { startOwnerWorker } from '../owner/client';
import { usePlace } from './organization';

const NAME_CHARS_MAX = 64;

/**
 * A tenant admin creates a cache. The server takes no cache without an owner key, and the owner key
 * is made for one cache id, which the server picks: so the owner module makes a key that nobody
 * keeps, the cache is created with it, and the first owner's key replaces it on the cache's page.
 */
export default function NewCacheForm({ tenant }: { tenant: string }) {
    const { base } = usePlace();
    const [name, setName] = useState('');
    const [failure, setFailure] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);

    const submit = async (): Promise<void> => {
        setBusy(true);
        setFailure(null);
        const started = startOwnerWorker(base);
        if (!started.ok) {
            setFailure(started.error);
            setBusy(false);
            return;
        }
        const key = await started.value.placeholder(tenant);
        await started.value.lock();
        if (!key.ok) {
            setFailure(key.error);
            setBusy(false);
            return;
        }
        router.post(
            `${base}/caches`,
            { display_name: name.trim(), owner_key: key.value },
            {
                onError: (errors) => setFailure(errors['display_name'] ?? Object.values(errors)[0] ?? null),
                onFinish: () => setBusy(false),
            },
        );
    };

    return (
        <form
            className="flex max-w-2xl flex-col items-start gap-4"
            data-state="new-cache"
            onSubmit={(event) => {
                event.preventDefault();
                void submit();
            }}
        >
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Cache name</FieldLabel>
                <Input
                    value={name}
                    onValueChange={(value) => setName(value)}
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={NAME_CHARS_MAX}
                />
                <FieldDescription className="notice text-code">
                    Up to 64 characters, unique in the tenant. The service's operators see it.
                </FieldDescription>
            </Field>
            {failure !== null && (
                <p className="notice error" role="alert">
                    {failure}
                </p>
            )}
            <p>
                You get the owner's scopes on the new cache and sign in again to hold them. Its page then makes its
                first owner.
            </p>
            <Button type="submit" data-variant="solid" disabled={busy || name.trim() === ''}>
                Create the cache
            </Button>
        </form>
    );
}
