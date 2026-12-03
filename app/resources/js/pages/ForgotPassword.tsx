import { Form, Link } from '@inertiajs/react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';

/** A link to reset the password, by email. The page says the same whether or not the email has an account. */
export default function ForgotPassword() {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Reset your password</h1>
            <AccountNotices />
            <p>Name the email of your account. We send it a link to choose a new password.</p>
            <Form action="/forgot-password" method="post" className="flex flex-col items-start gap-4">
                {({ errors, processing }) => (
                    <>
                        <TextField
                            name="email"
                            label="Email"
                            type="email"
                            autoComplete="username"
                            error={errors['email']}
                        />
                        <SubmitButton busy={processing}>Send the link</SubmitButton>
                    </>
                )}
            </Form>
            <p>
                <Link href="/log-in">Back to log in</Link>
            </p>
        </div>
    );
}
