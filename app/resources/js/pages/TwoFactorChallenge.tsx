import { Form, Link } from '@inertiajs/react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';

interface Props {
    /** A sign-in waits for its code, or a re-authentication does. */
    purpose: 'sign_in' | 'confirm';
}

/** The second factor: a code of the authenticator app, or a recovery code. */
export default function TwoFactorChallenge({ purpose }: Props) {
    const action = purpose === 'sign_in' ? '/two-factor-challenge' : '/confirm-password/two-factor';

    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>{purpose === 'sign_in' ? 'Two-factor sign-in' : 'Confirm it is you'}</h1>
            <AccountNotices />
            <p>
                Type the six-digit code your authenticator app shows for this account. Without the app, type one of your
                recovery codes; each works once.
            </p>
            <Form action={action} method="post" resetOnError className="flex flex-col items-start gap-4">
                {({ errors, processing }) => (
                    <>
                        <TextField
                            name="code"
                            label="Code"
                            autoComplete="one-time-code"
                            maxLength={64}
                            error={errors['code']}
                        />
                        <SubmitButton busy={processing}>Continue</SubmitButton>
                    </>
                )}
            </Form>
            {purpose === 'sign_in' && (
                <p>
                    Lost the app and the recovery codes? Ask the service's operators to reset two-factor sign-in.{' '}
                    <Link href="/log-in">Log in again</Link>
                </p>
            )}
        </div>
    );
}
