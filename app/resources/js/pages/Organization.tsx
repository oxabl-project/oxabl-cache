import { Link } from '@inertiajs/react';
import { AccountNotices } from '../parts/AccountForm';
import Facts from '../parts/Facts';
import { formatBytes, formatInstant } from '../parts/format';
import { ROLE_LABELS, type Role, usePlace } from '../parts/organization';
import OrganizationNav from '../parts/OrganizationNav';
import Panel from '../parts/Panel';

interface Metric {
    metric: string;
    value: number;
}

interface Usage {
    /** `YYYY-MM`, UTC. */
    month: string;
    /** Unix seconds; `null` before the first read of the month. */
    read_at: number | null;
    metrics: Metric[];
}

interface Props {
    organization: {
        id: string;
        name: string;
        has_tenant: boolean;
        members: number;
        deleting: boolean;
        /** Unix seconds; `null` unless the organization is deleting with a tenant. */
        delete_after: number | null;
    };
    role: Role;
    /** `null` without a tenant, or for a member who does not read it. */
    usage: Usage | null;
    can: {
        manage_members: boolean;
        read_audit_log: boolean;
        set_up_sign_in: boolean;
        read_usage: boolean;
        delete: boolean;
    };
}

const COUNT = new Intl.NumberFormat('en');

const METRICS: Readonly<Record<string, { label: string; show: (value: number) => string }>> = {
    stored_byte_days: { label: 'Stored', show: (value) => `${formatBytes(value)}-days` },
    egress_bytes: { label: 'Egress', show: formatBytes },
    requests: { label: 'Requests', show: (value) => COUNT.format(value) },
};

function UsagePanel({ usage }: { usage: Usage }) {
    return (
        <Panel id="usage" title={`Usage in ${usage.month}`}>
            {usage.read_at === null ? (
                <p className="notice" data-state="not-read">
                    Not read yet this month. The service reads it from the cache server once a day.
                </p>
            ) : (
                <>
                    <Facts
                        rows={usage.metrics.map(({ metric, value }) => {
                            const known = METRICS[metric];
                            return [
                                known?.label ?? metric,
                                known === undefined ? COUNT.format(value) : known.show(value),
                            ];
                        })}
                    />
                    <p className="notice" data-state="read">
                        Read from the cache server at {formatInstant(usage.read_at)}. Stored is the sum of each day's
                        stored bytes; all of the tenant's caches count.
                    </p>
                </>
            )}
        </Panel>
    );
}

/** An organization's home: whether its caches can be reached yet, its usage, and the account's role in it. */
export default function Organization({ organization, role, usage, can }: Props) {
    const tenantAdmin = usePlace().organization?.tenant_admin === true;

    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <OrganizationNav id={organization.id} name={organization.name} manager={can.manage_members} />
            <h1>{organization.name}</h1>
            <AccountNotices />
            {organization.deleting ? (
                <Panel id="deletion" title="Being deleted">
                    <p className="notice" data-state="deleting">
                        An owner deleted this organization. Its tenant is suspended, so nobody can sign in to its
                        caches, and its cache pages and invitations are closed.
                        {organization.delete_after !== null &&
                            ` The tenant, its caches and the organization are deleted after ${formatInstant(organization.delete_after)}.`}
                    </p>
                </Panel>
            ) : (
                <Panel id="caches" title="Caches">
                    {organization.has_tenant ? (
                        <div className="flex flex-col items-start gap-3">
                            <p>
                                {/* A full page load: the cache pages' policy names the identity provider. */}
                                <a href={`/orgs/${organization.id}/caches`}>
                                    {tenantAdmin ? 'Open the caches, or create one' : 'Sign in to the caches'}
                                </a>
                            </p>
                            {tenantAdmin && (
                                <p>
                                    <a href={`/orgs/${organization.id}/settings/sign-in`}>Sign-in settings</a>: the
                                    identity provider people sign in with, and the access policies that let them in.
                                </p>
                            )}
                        </div>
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
            )}
            {usage !== null && <UsagePanel usage={usage} />}
            <Panel id="membership" title="Your role">
                <p>
                    {ROLE_LABELS[role]} of {organization.name}, which has {organization.members}{' '}
                    {organization.members === 1 ? 'member' : 'members'}.
                </p>
            </Panel>
            {can.delete && !organization.deleting && (
                <Panel id="delete" title="Delete the organization">
                    <p>
                        <Link href={`/orgs/${organization.id}/deletion`}>Delete {organization.name}</Link>
                    </p>
                </Panel>
            )}
        </div>
    );
}
