import { Form, Link } from '@inertiajs/react';
import { Field, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';

interface Props {
    /** `missing`: no link was opened; `expired`: the link expired or was used. */
    state: 'ready' | 'missing' | 'expired';
    email: string | null;
}

/** The new password. The link's token stays on the server: the page never has it. */
export default function ResetPassword({ state, email }: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Choose a new password</h1>
            <AccountNotices />
            {state === 'ready' ? (
                <Form action="/reset-password" method="post" resetOnError className="flex flex-col items-start gap-4">
                    {({ errors, processing }) => (
                        <>
                            <Field className="flex w-full flex-col gap-1">
                                <FieldLabel>Email</FieldLabel>
                                <Input type="email" value={email ?? ''} autoComplete="username" readOnly />
                            </Field>
                            <TextField
                                name="password"
                                label="New password"
                                type="password"
                                autoComplete="new-password"
                                description="At least 12 characters."
                                error={errors['password']}
                            />
                            <TextField
                                name="password_confirmation"
                                label="The new password again"
                                type="password"
                                autoComplete="new-password"
                            />
                            <SubmitButton busy={processing}>Set the password</SubmitButton>
                        </>
                    )}
                </Form>
            ) : (
                <section className="flex flex-col gap-4" data-state={state}>
                    <p className="notice error" role="alert">
                        {state === 'expired'
                            ? 'This link has expired or was used already.'
                            : 'Open the link from the reset mail to choose a new password.'}
                    </p>
                    <p>
                        <Link href="/forgot-password">Ask for a new link</Link>
                    </p>
                </section>
            )}
        </div>
    );
}
