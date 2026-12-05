import { Form, Link, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';
import Panel from '../parts/Panel';

interface Props {
    enabled: boolean;
    /** During the setup only: the secret to type into the app, and the address of its QR code. */
    setup: { secret: string; qr: string } | null;
    /** The recovery codes not used yet, while two-factor sign-in is on. */
    codes_left: number | null;
    /** The account is an operator of the console, which needs two-factor sign-in. */
    operator: boolean;
}

/** Two-factor sign-in: an authenticator app's code at every sign-in and re-authentication. */
export default function TwoFactor({ enabled, setup, codes_left, operator }: Props) {
    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <p>
                <Link href="/account">Account</Link>
            </p>
            <h1>Two-factor sign-in</h1>
            <AccountNotices />
            {operator && (
                <p className="notice" data-state="operator">
                    The operator console needs two-factor sign-in on your account.
                </p>
            )}
            {enabled ? <On codesLeft={codes_left ?? 0} /> : setup === null ? <Off /> : <Setup setup={setup} />}
        </div>
    );
}

function Off() {
    return (
        <Panel id="off" title="Off">
            <p>
                With two-factor sign-in, every log-in and every confirmation also asks for a code from an authenticator
                app (TOTP) on your phone.
            </p>
            <Form action="/account/two-factor" method="post">
                {({ processing }) => <SubmitButton busy={processing}>Set up two-factor sign-in</SubmitButton>}
            </Form>
        </Panel>
    );
}

function Setup({ setup }: { setup: { secret: string; qr: string } }) {
    return (
        <Panel id="setup" title="Set up">
            <p>Scan the QR code with your authenticator app, or type the key into it. Then type the code it shows.</p>
            <img src={setup.qr} alt="QR code of the key" width={200} height={200} />
            <p>
                Key <code data-state="secret">{setup.secret}</code>
            </p>
            <Form
                action="/account/two-factor/confirmation"
                method="post"
                resetOnError
                className="flex max-w-xl flex-col items-start gap-4"
            >
                {({ errors, processing }) => (
                    <>
                        <TextField
                            name="code"
                            label="Code from the app"
                            autoComplete="one-time-code"
                            maxLength={64}
                            error={errors['code']}
                        />
                        <SubmitButton busy={processing}>Turn on</SubmitButton>
                    </>
                )}
            </Form>
        </Panel>
    );
}

function On({ codesLeft }: { codesLeft: number }) {
    const [busy, setBusy] = useState(false);
    const act = (method: 'post' | 'delete', path: string): void => {
        setBusy(true);
        router.visit(path, { method, onFinish: () => setBusy(false) });
    };

    return (
        <>
            <Panel id="on" title="On">
                <p data-state="on">Every log-in and every confirmation asks for a code from your authenticator app.</p>
                <Button disabled={busy} onClick={() => act('delete', '/account/two-factor')}>
                    Turn off
                </Button>
            </Panel>
            <Panel id="recovery-codes" title="Recovery codes">
                <p>
                    {codesLeft === 1 ? '1 recovery code is' : `${codesLeft} recovery codes are`} left. New codes replace
                    all of them.
                </p>
                <Button disabled={busy} onClick={() => act('post', '/account/two-factor/recovery-codes')}>
                    Make new recovery codes
                </Button>
            </Panel>
        </>
    );
}
