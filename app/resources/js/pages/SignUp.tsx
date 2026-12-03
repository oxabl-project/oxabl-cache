import { Form, Link } from '@inertiajs/react';
import {
    AccountNotices,
    NotTheCacheSignIn,
    ProviderLinks,
    type ProviderChoice,
    SubmitButton,
    TextField,
} from '../parts/AccountForm';

interface Props {
    providers: ProviderChoice[];
}

/** A new account of the hosted service: a name, an email and a password, or a provider. */
export default function SignUp({ providers }: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Sign up</h1>
            <AccountNotices />
            <Form
                action="/sign-up"
                method="post"
                resetOnError={['password', 'password_confirmation']}
                className="flex flex-col items-start gap-4"
            >
                {({ errors, processing }) => (
                    <>
                        <TextField name="name" label="Name" autoComplete="name" error={errors['name']} />
                        <TextField
                            name="email"
                            label="Email"
                            type="email"
                            autoComplete="email"
                            error={errors['email']}
                        />
                        <TextField
                            name="password"
                            label="Password"
                            type="password"
                            autoComplete="new-password"
                            description="At least 12 characters."
                            error={errors['password']}
                        />
                        <TextField
                            name="password_confirmation"
                            label="The password again"
                            type="password"
                            autoComplete="new-password"
                        />
                        <SubmitButton busy={processing}>Sign up</SubmitButton>
                    </>
                )}
            </Form>
            <ProviderLinks providers={providers} verb="Sign up" />
            <p>
                Have an account? <Link href="/log-in">Log in</Link>.
            </p>
            <NotTheCacheSignIn />
        </div>
    );
}
