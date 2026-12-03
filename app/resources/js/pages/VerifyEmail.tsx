import { Form, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { AccountNotices, SubmitButton } from '../parts/AccountForm';

interface Props {
    email: string;
}

/** The one page an account reaches before it opens the link of its verification mail. */
export default function VerifyEmail({ email }: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Verify your email</h1>
            <AccountNotices />
            <p>
                We sent a link to <span className="text-code">{email}</span>. Open it to use your account. It works for
                60 minutes.
            </p>
            <div className="flex flex-wrap items-center gap-3">
                <Form action="/verify-email" method="post">
                    {({ processing }) => <SubmitButton busy={processing}>Send a new link</SubmitButton>}
                </Form>
                <Button onClick={() => router.post('/log-out')}>Log out</Button>
            </div>
        </div>
    );
}
