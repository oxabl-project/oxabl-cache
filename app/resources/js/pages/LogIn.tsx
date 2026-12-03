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

/** Log-in to an account of the hosted service, with a password or a provider. */
export default function LogIn({ providers }: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Log in</h1>
            <AccountNotices />
            <Form
                action="/log-in"
                method="post"
                resetOnError={['password']}
                className="flex flex-col items-start gap-4"
            >
                {({ errors, processing }) => (
                    <>
                        <TextField
                            name="email"
                            label="Email"
                            type="email"
                            autoComplete="username"
                            error={errors['email']}
                        />
                        <TextField
                            name="password"
                            label="Password"
                            type="password"
                            autoComplete="current-password"
                            error={errors['password']}
                        />
                        <SubmitButton busy={processing}>Log in</SubmitButton>
                    </>
                )}
            </Form>
            <ProviderLinks providers={providers} verb="Log in" />
            <p>
                <Link href="/forgot-password">Forgot your password?</Link> No account yet?{' '}
                <Link href="/sign-up">Sign up</Link>.
            </p>
            <NotTheCacheSignIn />
        </div>
    );
}
