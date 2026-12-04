import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { useState } from 'react';
import { beginProof } from '../sign-in/flow';
import { usePlace } from './organization';
import { type Issuer, type Panel, type SignInPair, settingsPath } from './settings';

interface Props {
    signIn: Panel<SignInPair | null>;
    issuers: Panel<Issuer[]>;
}

/** The pair people sign in with, a button to clear it, and the form that checks and sets a new one. */
export default function SignInPairPanel({ signIn, issuers }: Props) {
    return (
        <section aria-labelledby="sign-in-pair" className="flex flex-col gap-4 border-t pt-6">
            <h2 id="sign-in-pair">Sign-in issuer and client id</h2>
            {signIn.status === 'failed' ? (
                <p className="notice error" role="alert">
                    The sign-in pair could not be read: {signIn.message}
                </p>
            ) : (
                <CurrentPair pair={signIn.value} />
            )}
            {issuers.status === 'failed' ? (
                <p className="notice error" role="alert">
                    The registered issuers could not be read: {issuers.message}
                </p>
            ) : (
                <NewPairForm issuers={issuers.value} current={signIn.status === 'ready' ? signIn.value : null} />
            )}
        </section>
    );
}

function CurrentPair({ pair }: { pair: SignInPair | null }) {
    const { base } = usePlace();
    const [busy, setBusy] = useState(false);
    if (pair === null) {
        return (
            <p className="notice" data-state="no-sign-in">
                No sign-in pair is set. Nobody can sign in to the dashboard until you set one below.
            </p>
        );
    }
    const clear = (): void => {
        setBusy(true);
        router.delete(settingsPath(base), { onFinish: () => setBusy(false) });
    };

    return (
        <div className="flex flex-col items-start gap-4">
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1">
                <dt className="notice">Issuer</dt>
                <dd>
                    <code>{pair.issuer}</code>
                </dd>
                <dt className="notice">Client id</dt>
                <dd>
                    <code>{pair.client_id}</code>
                </dd>
            </dl>
            <Button disabled={busy} onClick={clear}>
                Clear the sign-in pair
            </Button>
        </div>
    );
}

function NewPairForm({ issuers, current }: { issuers: Issuer[]; current: SignInPair | null }) {
    const { base } = usePlace();
    const [issuer, setIssuer] = useState(current?.issuer ?? issuers[0]?.issuer ?? '');
    const [clientId, setClientId] = useState('');
    const [failure, setFailure] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);
    if (issuers.length === 0) {
        return (
            <p className="notice">
                No OIDC issuer is registered for this tenant. Register one first (POST /v1/tenant/oidc/issuers), then
                set it here.
            </p>
        );
    }

    async function check(): Promise<void> {
        setBusy(true);
        setFailure(null);
        const started = await beginProof(
            issuer,
            clientId.trim(),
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
        <div role="group" aria-labelledby="new-pair" className="flex max-w-2xl flex-col items-start gap-4">
            <h3 id="new-pair" className="text-body">
                Set a new pair
            </h3>
            <p>
                Name the client id of the tenant's registration at the identity provider. You then sign in with the pair
                once, which proves the registration is the tenant's, and confirm the identity before the pair is set.
            </p>
            <div className="flex w-full flex-col gap-1">
                <label htmlFor="pair-issuer" className="notice">
                    Issuer
                </label>
                <select
                    id="pair-issuer"
                    className="border-rule-strong bg-paper text-ink w-full border px-3 py-2"
                    value={issuer}
                    onChange={(event) => setIssuer(event.target.value)}
                >
                    {issuers.map((item) => (
                        <option key={item.issuer} value={item.issuer}>
                            {item.issuer}
                        </option>
                    ))}
                </select>
            </div>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Client id</FieldLabel>
                <Input
                    value={clientId}
                    onValueChange={(value) => setClientId(value)}
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={256}
                />
                <FieldDescription className="notice text-code">
                    The redirect address to register there is {window.location.origin}
                    {base}/sign-in/callback.
                </FieldDescription>
            </Field>
            {failure !== null && (
                <p className="notice error" role="alert">
                    {failure}
                </p>
            )}
            <Button data-variant="solid" disabled={busy || clientId.trim() === ''} onClick={() => void check()}>
                Check this pair
            </Button>
        </div>
    );
}
