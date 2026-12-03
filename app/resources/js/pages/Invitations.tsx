import { Form, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';
import { formatTimestamp } from '../parts/format';
import { ROLE_LABELS, ROLES_GRANT_NOTHING_ON_THE_CACHE_SERVER, type Role } from '../parts/organization';
import OrganizationNav from '../parts/OrganizationNav';
import Panel from '../parts/Panel';
import RoleSelect from '../parts/RoleSelect';

interface InvitationRow {
    id: number;
    email: string;
    role: Role;
    sent_at: string;
    expires_at: string;
    expired: boolean;
    /** Whether the viewer may resend or revoke it. */
    manageable: boolean;
}

interface Props {
    organization: { id: string; name: string };
    invitations: InvitationRow[];
    /** The roles the viewer may invite with. */
    roles: Role[];
    pending_max: number;
}

/** A new invitation by email, and the invitations not yet accepted. */
export default function Invitations({ organization, invitations, roles, pending_max }: Props) {
    return (
        <div className="flex max-w-4xl flex-col gap-8">
            <OrganizationNav id={organization.id} name={organization.name} manager />
            <h1>Invitations</h1>
            <AccountNotices />
            <Panel id="invite" title="Invite someone">
                <InviteForm organization={organization.id} roles={roles} />
            </Panel>
            <Panel id="waiting" title="Not accepted yet">
                <p className="notice">
                    A link works once, for seven days, and only for an account with the invited email. At most{' '}
                    {pending_max} invitations wait at once.
                </p>
                <InvitationTable organization={organization.id} invitations={invitations} />
            </Panel>
        </div>
    );
}

function InviteForm({ organization, roles }: { organization: string; roles: Role[] }) {
    const [role, setRole] = useState<Role>('member');

    return (
        <Form
            action={`/orgs/${organization}/invitations`}
            method="post"
            resetOnSuccess
            className="flex max-w-xl flex-col items-start gap-4"
        >
            {({ errors, processing }) => (
                <>
                    <TextField name="email" label="Email" type="email" autoComplete="off" error={errors['email']} />
                    <RoleSelect id="invite-role" label="Role" roles={roles} value={role} onChange={setRole} />
                    <p className="notice">{ROLES_GRANT_NOTHING_ON_THE_CACHE_SERVER}</p>
                    <SubmitButton busy={processing}>Send the invitation</SubmitButton>
                </>
            )}
        </Form>
    );
}

function InvitationTable({ organization, invitations }: { organization: string; invitations: InvitationRow[] }) {
    const [busy, setBusy] = useState(false);
    if (invitations.length === 0) {
        return (
            <p className="notice" data-state="no-invitation">
                No invitation is waiting.
            </p>
        );
    }
    const done = { onFinish: () => setBusy(false) };
    const resend = (id: number): void => {
        setBusy(true);
        router.post(`/orgs/${organization}/invitations/${String(id)}/resend`, {}, done);
    };
    const revoke = (id: number): void => {
        setBusy(true);
        router.delete(`/orgs/${organization}/invitations/${String(id)}`, done);
    };

    return (
        <div className="overflow-x-auto">
            <table className="caches">
                <caption className="sr-only">Invitations not accepted yet</caption>
                <thead>
                    <tr>
                        <th scope="col">Email</th>
                        <th scope="col">Role</th>
                        <th scope="col">Sent</th>
                        <th scope="col">Link works until</th>
                        <th scope="col">Change</th>
                    </tr>
                </thead>
                <tbody>
                    {invitations.map((invitation) => (
                        <tr key={invitation.id}>
                            <th scope="row">
                                <span className="text-code">{invitation.email}</span>
                            </th>
                            <td>{ROLE_LABELS[invitation.role]}</td>
                            <td>{formatTimestamp(invitation.sent_at)}</td>
                            <td>{invitation.expired ? 'Expired' : formatTimestamp(invitation.expires_at)}</td>
                            <td>
                                {invitation.manageable && (
                                    <div className="flex flex-wrap gap-2">
                                        <Button
                                            disabled={busy}
                                            aria-label={`Resend the invitation for ${invitation.email}`}
                                            onClick={() => resend(invitation.id)}
                                        >
                                            Resend
                                        </Button>
                                        <Button
                                            disabled={busy}
                                            aria-label={`Revoke the invitation for ${invitation.email}`}
                                            onClick={() => revoke(invitation.id)}
                                        >
                                            Revoke
                                        </Button>
                                    </div>
                                )}
                            </td>
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    );
}
