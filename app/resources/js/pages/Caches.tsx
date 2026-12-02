import { Form, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldError, FieldLabel } from '@ui-sdk/react/field';
import { Meter, MeterLabel, MeterTrack, MeterIndicator, MeterValue } from '@ui-sdk/react/meter';
import { PasswordInput, PasswordInputControl, PasswordInputToggle } from '@ui-sdk/react/password-input';
import OwnerPanel from '../parts/OwnerPanel';

interface Quota {
    hard_bytes: number;
    live_bytes: number;
    pending_bytes: number;
    stored_bytes: number;
    reclaimable_bytes: number;
}

interface Cache {
    id: string;
    display_name: string;
    scopes: string[];
    epoch: number;
    roster_version: number;
    quota: Quota;
}

interface Me {
    tenant: string;
    principal: string;
    tenant_admin: boolean;
    caches: Cache[];
}

interface Props {
    me: Me | null;
}

export default function Caches({ me }: Props) {
    return (
        <main className="mx-auto flex max-w-3xl flex-col gap-8 px-6 py-12">
            <header className="flex items-baseline justify-between">
                <h1 className="text-2xl font-medium">Caches</h1>
                {me && <Button onClick={() => router.delete('/session')}>Sign out</Button>}
            </header>
            {me ? <CacheList me={me} /> : <SignIn />}
            {me && <OwnerPanel />}
        </main>
    );
}

function SignIn() {
    return (
        <Form action="/session" method="post" className="flex max-w-md flex-col gap-4">
            {({ errors, processing }) => (
                <>
                    <Field name="token" invalid={errors.token ? true : undefined}>
                        <FieldLabel>Token</FieldLabel>
                        <PasswordInput name="token" required>
                            <PasswordInputControl />
                            <PasswordInputToggle aria-label="Show token">Show</PasswordInputToggle>
                        </PasswordInput>
                        {errors.token && <FieldError match>{errors.token}</FieldError>}
                    </Field>
                    <Button type="submit" disabled={processing}>
                        Sign in
                    </Button>
                </>
            )}
        </Form>
    );
}

function CacheList({ me }: { me: Me }) {
    if (me.caches.length === 0) {
        return <p>No caches yet.</p>;
    }

    return (
        <ul className="flex flex-col gap-6">
            {me.caches.map((cache) => (
                <li key={cache.id} className="flex flex-col gap-2 border-b pb-6">
                    <div className="flex items-baseline justify-between gap-4">
                        <h2 className="text-lg font-medium">{cache.display_name}</h2>
                        <code className="text-sm">{cache.id}</code>
                    </div>
                    <p className="text-sm">{cache.scopes.length > 0 ? cache.scopes.join(', ') : 'tenant admin'}</p>
                    {cache.quota.hard_bytes > 0 && (
                        <Meter
                            value={cache.quota.live_bytes + cache.quota.pending_bytes}
                            max={cache.quota.hard_bytes}
                            format={{ style: 'percent' }}
                        >
                            <MeterLabel>Quota</MeterLabel>
                            <MeterValue />
                            <MeterTrack>
                                <MeterIndicator />
                            </MeterTrack>
                        </Meter>
                    )}
                </li>
            ))}
        </ul>
    );
}
