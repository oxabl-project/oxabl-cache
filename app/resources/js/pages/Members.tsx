import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { AccountNotices } from '../parts/AccountForm';
import { ROLE_LABELS, ROLES_GRANT_NOTHING_ON_THE_CACHE_SERVER, type Role } from '../parts/organization';
import OrganizationNav from '../parts/OrganizationNav';
import RoleSelect from '../parts/RoleSelect';

interface MemberRow {
    id: number;
    name: string;
    email: string;
    role: Role;
    you: boolean;
    /** The roles the viewer may give this member; empty when it may not change the role. */
    roles: Role[];
    removable: boolean;
}

interface Props {
    organization: { id: string; name: string };
    members: MemberRow[];
    can_invite: boolean;
}

/** The members and their roles, with what the viewer may change. */
export default function Members({ organization, members, can_invite }: Props) {
    return (
        <div className="flex max-w-4xl flex-col gap-8">
            <OrganizationNav id={organization.id} name={organization.name} manager={can_invite} />
            <h1>Members</h1>
            <AccountNotices />
            <p className="notice" data-state="roles-are-the-apps">
                {ROLES_GRANT_NOTHING_ON_THE_CACHE_SERVER}
            </p>
            <div className="overflow-x-auto">
                <table className="caches">
                    <caption className="sr-only">Members</caption>
                    <thead>
                        <tr>
                            <th scope="col">Name</th>
                            <th scope="col">Email</th>
                            <th scope="col">Role</th>
                            <th scope="col">Change</th>
                        </tr>
                    </thead>
                    <tbody>
                        {members.map((member) => (
                            <MemberLine key={member.id} organization={organization.id} member={member} />
                        ))}
                    </tbody>
                </table>
            </div>
        </div>
    );
}

function MemberLine({ organization, member }: { organization: string; member: MemberRow }) {
    const [role, setRole] = useState<Role>(member.role);
    const [busy, setBusy] = useState(false);
    const path = `/orgs/${organization}/members/${String(member.id)}`;
    const done = { onFinish: () => setBusy(false) };
    const save = (): void => {
        setBusy(true);
        router.put(path, { role }, done);
    };
    const remove = (): void => {
        setBusy(true);
        router.delete(path, done);
    };

    return (
        <tr>
            <th scope="row">
                {member.name}
                {member.you && ' (you)'}
            </th>
            <td>
                <span className="text-code">{member.email}</span>
            </td>
            <td>
                {member.roles.length === 0 ? (
                    ROLE_LABELS[member.role]
                ) : (
                    <div className="flex flex-wrap items-end gap-2">
                        <RoleSelect
                            id={`role-${String(member.id)}`}
                            label={`Role of ${member.email}`}
                            roles={member.roles}
                            value={role}
                            onChange={setRole}
                            disabled={busy}
                        />
                        <Button disabled={busy || role === member.role} onClick={save}>
                            Save
                        </Button>
                    </div>
                )}
            </td>
            <td>
                {member.removable && (
                    <Button
                        disabled={busy}
                        aria-label={`${member.you ? 'Leave' : 'Remove'} ${member.email}`}
                        onClick={remove}
                    >
                        {member.you ? 'Leave' : 'Remove'}
                    </Button>
                )}
            </td>
        </tr>
    );
}
