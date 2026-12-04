import { Link } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';

interface Props {
    /** Set only by the hosted service. */
    hosted?: true;
    /** The name of the account that is logged in, in the hosted service. */
    account?: string | null;
}

export default function Welcome({ hosted, account }: Props) {
    if (hosted !== true) {
        return <h1>oxabl-cache</h1>;
    }

    return (
        <div className="flex max-w-2xl flex-col gap-6">
            <h1>oxabl-cache</h1>
            <p>A zero-knowledge remote compile cache for oxabl, hosted for your team.</p>
            {typeof account === 'string' ? (
                <div className="flex flex-wrap items-center gap-3">
                    <p>Logged in as {account}.</p>
                    <Button render={<Link href="/account" />}>Your account</Button>
                </div>
            ) : (
                <div className="flex flex-wrap gap-3">
                    <Button data-variant="solid" render={<Link href="/sign-up" />}>
                        Sign up
                    </Button>
                    <Button render={<Link href="/log-in" />}>Log in</Button>
                </div>
            )}
        </div>
    );
}
