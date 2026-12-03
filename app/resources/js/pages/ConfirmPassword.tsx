import { Form } from '@inertiajs/react';
import { AccountNotices, type ProviderChoice, SubmitButton, TextField } from '../parts/AccountForm';

interface Props {
    has_password: boolean;
    /** For an account without a password: the linked providers it can sign in with again. */
    providers: ProviderChoice[];
}

/** Proof that it is still you, before an action that changes how the account is reached. It lasts ten minutes. */
export default function ConfirmPassword({ has_password, providers }: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Confirm it is you</h1>
            <AccountNotices />
            {has_password ? (
                <Form action="/confirm-password" method="post" resetOnError className="flex flex-col items-start gap-4">
                    {({ errors, processing }) => (
                        <>
                            <TextField
                                name="password"
                                label="Password"
                                type="password"
                                autoComplete="current-password"
                                error={errors['password']}
                            />
                            <SubmitButton busy={processing}>Confirm</SubmitButton>
                        </>
                    )}
                </Form>
            ) : (
                <div className="flex flex-col items-start gap-4">
                    <p>Sign in again with a provider linked to your account.</p>
                    {providers.map((provider) => (
                        <Form key={provider.id} action={`/confirm-password/${provider.id}`} method="post">
                            {({ processing }) => (
                                <SubmitButton busy={processing}>{`Confirm with ${provider.label}`}</SubmitButton>
                            )}
                        </Form>
                    ))}
                </div>
            )}
        </div>
    );
}
