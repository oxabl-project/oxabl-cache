import { Form, Link, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';
import OrganizationList, { type OrganizationRow } from '../parts/OrganizationList';
import Panel from '../parts/Panel';

interface Props {
    account: { name: string; email: string; has_password: boolean; two_factor: boolean };
    providers: { id: string; label: string; linked: boolean; offered: boolean }[];
    /** Whether a confirmation of the last ten minutes covers linking and unlinking now. */
    recently_confirmed: boolean;
    organizations: OrganizationRow[];
}

/** The account: its name and email, its password, and the providers it logs in with. */
export default function Account({ account, providers, recently_confirmed, organizations }: Props) {
    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <div className="flex flex-wrap items-center justify-between gap-4">
                <h1>Account</h1>
                <Button onClick={() => router.post('/log-out')}>Log out</Button>
            </div>
            <AccountNotices />
            <Panel id="profile" title="Profile">
                <p className="notice">
                    Email <span className="text-code">{account.email}</span>
                </p>
                <Form action="/account" method="put" className="flex max-w-xl flex-col items-start gap-4">
                    {({ errors, processing }) => (
                        <>
                            <TextField
                                name="name"
                                label="Name"
                                autoComplete="name"
                                defaultValue={account.name}
                                error={errors['name']}
                            />
                            <SubmitButton busy={processing}>Save the name</SubmitButton>
                        </>
                    )}
                </Form>
            </Panel>
            <Panel id="password" title="Password">
                <PasswordForm hasPassword={account.has_password} />
            </Panel>
            <Panel id="two-factor" title="Two-factor sign-in">
                <p className="notice" data-state={account.two_factor ? 'on' : 'off'}>
                    {account.two_factor
                        ? 'On: every log-in and confirmation asks for a code from your authenticator app.'
                        : 'Off.'}
                </p>
                <p>
                    <Link href="/account/two-factor">
                        {account.two_factor ? 'Manage two-factor sign-in' : 'Set up two-factor sign-in'}
                    </Link>
                </p>
            </Panel>
            <Panel id="providers" title="Log in with">
                <ProviderList providers={providers} recentlyConfirmed={recently_confirmed} />
            </Panel>
            <Panel id="organizations" title="Organizations">
                <OrganizationList organizations={organizations} />
                <p>
                    <Link href="/orgs/create">New organization</Link>
                </p>
            </Panel>
        </div>
    );
}

function PasswordForm({ hasPassword }: { hasPassword: boolean }) {
    return (
        <Form
            action="/account/password"
            method="put"
            resetOnSuccess
            resetOnError
            className="flex max-w-xl flex-col items-start gap-4"
        >
            {({ errors, processing }) => (
                <>
                    {hasPassword ? (
                        <TextField
                            name="current_password"
                            label="Current password"
                            type="password"
                            autoComplete="current-password"
                            error={errors['current_password']}
                        />
                    ) : (
                        <p className="notice">
                            Your account has no password yet. Setting one asks you to confirm it is you first.
                        </p>
                    )}
                    <TextField
                        name="password"
                        label="New password"
                        type="password"
                        autoComplete="new-password"
                        description="At least 12 characters. Your other sessions end."
                        error={errors['password']}
                    />
                    <TextField
                        name="password_confirmation"
                        label="The new password again"
                        type="password"
                        autoComplete="new-password"
                    />
                    <SubmitButton busy={processing}>
                        {hasPassword ? 'Change the password' : 'Set a password'}
                    </SubmitButton>
                </>
            )}
        </Form>
    );
}

function ProviderList({ providers, recentlyConfirmed }: { providers: Props['providers']; recentlyConfirmed: boolean }) {
    const [busy, setBusy] = useState(false);
    if (providers.length === 0) {
        return <p className="notice">No provider is set up for this service.</p>;
    }
    const act = (method: 'post' | 'delete', id: string): void => {
        setBusy(true);
        router.visit(`/account/providers/${id}`, { method, onFinish: () => setBusy(false) });
    };

    return (
        <div className="flex flex-col gap-4">
            <p className="notice">
                {recentlyConfirmed
                    ? 'You confirmed it is you in the last ten minutes.'
                    : 'Linking and unlinking ask you to confirm it is you first.'}
            </p>
            <table className="caches">
                <caption className="sr-only">Providers</caption>
                <thead>
                    <tr>
                        <th scope="col">Provider</th>
                        <th scope="col">State</th>
                        <th scope="col">Change</th>
                    </tr>
                </thead>
                <tbody>
                    {providers.map((provider) => (
                        <tr key={provider.id}>
                            <th scope="row">{provider.label}</th>
                            <td>{provider.linked ? 'Linked' : 'Not linked'}</td>
                            <td>
                                {provider.linked ? (
                                    <Button
                                        disabled={busy}
                                        aria-label={`Unlink ${provider.label}`}
                                        onClick={() => act('delete', provider.id)}
                                    >
                                        Unlink
                                    </Button>
                                ) : (
                                    <Button
                                        disabled={busy}
                                        aria-label={`Link ${provider.label}`}
                                        onClick={() => act('post', provider.id)}
                                    >
                                        Link
                                    </Button>
                                )}
                            </td>
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    );
}
