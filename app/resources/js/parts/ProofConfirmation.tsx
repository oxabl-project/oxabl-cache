import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { SETTINGS_PATH, type WaitingProof } from './settings';

/** The identity a check of a new pair signed in as, for the admin to confirm before the pair is set. */
export default function ProofConfirmation({ proof }: { proof: WaitingProof }) {
    const [busy, setBusy] = useState(false);
    const options = { onFinish: () => setBusy(false) };
    const confirm = (): void => {
        setBusy(true);
        router.put(SETTINGS_PATH, {}, options);
    };
    const cancel = (): void => {
        setBusy(true);
        router.delete(`${SETTINGS_PATH}/proof`, options);
    };

    return (
        <section aria-labelledby="proof-heading" className="flex flex-col gap-4 border-t pt-6">
            <h2 id="proof-heading">Confirm the new sign-in pair</h2>
            <p>
                The identity provider signed this person in with the new pair. If it is you, use the pair: people then
                sign in with it.
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1">
                <dt className="notice">Name</dt>
                <dd>{proof.identity.name ?? 'not given'}</dd>
                <dt className="notice">Email</dt>
                <dd>{proof.identity.email ?? 'not given'}</dd>
                <dt className="notice">Subject</dt>
                <dd>
                    <code>{proof.identity.subject}</code>
                </dd>
                <dt className="notice">Issuer</dt>
                <dd>
                    <code>{proof.issuer}</code>
                </dd>
                <dt className="notice">Client id</dt>
                <dd>
                    <code>{proof.client_id}</code>
                </dd>
            </dl>
            <div className="flex flex-wrap gap-4">
                <Button data-variant="solid" disabled={busy} onClick={confirm}>
                    Use this pair
                </Button>
                <Button disabled={busy} onClick={cancel}>
                    Cancel
                </Button>
            </div>
        </section>
    );
}
