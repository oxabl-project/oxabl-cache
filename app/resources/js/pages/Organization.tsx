import { AccountNotices } from '../parts/AccountForm';
import { ROLE_LABELS, type Role } from '../parts/organization';
import OrganizationNav from '../parts/OrganizationNav';
import Panel from '../parts/Panel';

interface Props {
    organization: { id: string; name: string; has_tenant: boolean; members: number };
    role: Role;
    can: { manage_members: boolean; read_audit_log: boolean; set_up_sign_in: boolean };
}

/** An organization's home: whether its caches can be reached yet, and the account's role in it. */
export default function Organization({ organization, role, can }: Props) {
    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <OrganizationNav id={organization.id} name={organization.name} manager={can.manage_members} />
            <h1>{organization.name}</h1>
            <AccountNotices />
            <Panel id="caches" title="Caches">
                {organization.has_tenant ? (
                    <p>
                        {/* A full page load: the cache pages' policy names the identity provider. */}
                        <a href={`/orgs/${organization.id}/caches`}>Sign in to the caches</a>
                    </p>
                ) : (
                    <div className="flex flex-col items-start gap-3">
                        <p className="notice" data-state="no-tenant">
                            The identity provider is not set up yet, so nobody can sign in to this organization's
                            caches.
                            {can.set_up_sign_in
                                ? " As an owner, you set it up, and that creates the organization's tenant."
                                : ' An owner of the organization sets it up.'}
                        </p>
                        {can.set_up_sign_in && (
                            // A full page load: each step of the wizard has its own policy.
                            <a href={`/orgs/${organization.id}/identity-provider`}>Set up the identity provider</a>
                        )}
                    </div>
                )}
            </Panel>
            <Panel id="membership" title="Your role">
                <p>
                    {ROLE_LABELS[role]} of {organization.name}, which has {organization.members}{' '}
                    {organization.members === 1 ? 'member' : 'members'}.
                </p>
            </Panel>
        </div>
    );
}
