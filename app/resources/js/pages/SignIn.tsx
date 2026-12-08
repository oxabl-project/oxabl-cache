import { Link } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { usePlace } from '../parts/organization';
import { beginSignIn } from '../sign-in/flow';

type State = 'ready' | 'not_set_up' | 'tenant_needed' | 'failed' | 'no_tenant';

interface Props {
    state: State;
    tenant: string | null;
    reason: 'expired' | 'signedout' | 'reauthenticate' | 'owner_scope' | 'tenant_admin' | null;
    detail: string | null;
}

const REASONS: Readonly<Record<string, string>> = {
    expired: 'Your session ended. Sign in again.',
    signedout: 'You are signed out.',
    reauthenticate: 'Sign in again to change a tenant: the console asks for a sign-in from the last 10 minutes.',
    tenant_admin:
        'Sign in to the caches as a tenant administrator: the sign-in settings are for tenant administrators.',
    owner_scope:
        "You hold the owner's scopes on the cache now. Sign in again: a session keeps the scopes it was opened with. The cache's page comes next.",
};

const TENANT_NEEDED =
    'This server hosts several tenants. Open the dashboard from the link your tenant admin gave you: it carries the tenant in the address.';

/** The reason for the visit and the state show in the same frame, so the line that says why does not push the state down. */
export default function SignIn({ state, tenant, reason, detail }: Props) {
    const { organization, base } = usePlace();
    const [failure, setFailure] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);
    const shown: State = failure === null ? state : 'failed';

    async function start(): Promise<void> {
        setBusy(true);
        const started = await beginSignIn(
            tenant,
            { origin: window.location.origin, storage: window.sessionStorage },
            base,
        );
        if (started.ok) {
            window.location.assign(started.value);
            return;
        }
        setBusy(false);
        setFailure(started.error.message);
    }

    return (
        <div className="flex max-w-2xl flex-col gap-6">
            <h1>Sign in</h1>
            <p role="status" className="notice min-h-[1.5em]">
                {reason === null ? '' : (REASONS[reason] ?? '')}
            </p>
            {shown === 'ready' && (
                <section className="flex flex-col items-start gap-4">
                    <p>Sign in with your organisation's identity provider.</p>
                    <Button data-variant="solid" disabled={busy} onClick={() => void start()}>
                        Sign in
                    </Button>
                </section>
            )}
            {shown === 'not_set_up' && (
                <section className="flex flex-col gap-4">
                    <h2>Sign-in is not set up</h2>
                    <p>
                        This cache server has no identity provider for sign-in. A tenant admin registers one and gives
                        it a login client. Until then, use the command line with a token.
                    </p>
                </section>
            )}
            {shown === 'no_tenant' && (
                <section className="flex flex-col gap-4" data-state="no-tenant">
                    <h2>The identity provider is not set up yet</h2>
                    <p>
                        {organization === null ? 'This organization' : organization.name} has no identity provider for
                        cache sign-in yet, so nobody can sign in to its caches. An owner of the organization sets it up.
                    </p>
                    {organization !== null && (
                        <p>
                            <Link href={base}>Back to {organization.name}</Link>
                        </p>
                    )}
                </section>
            )}
            {shown === 'tenant_needed' && (
                <section className="flex flex-col gap-4">
                    <h2>Sign-in cannot start</h2>
                    <p className="notice">{TENANT_NEEDED}</p>
                </section>
            )}
            {shown === 'failed' && (
                <section className="flex flex-col gap-4">
                    <h2>Sign-in cannot start</h2>
                    <p className="notice error" role="alert">
                        {failure ?? detail ?? 'The sign-in could not start.'}
                    </p>
                </section>
            )}
        </div>
    );
}
