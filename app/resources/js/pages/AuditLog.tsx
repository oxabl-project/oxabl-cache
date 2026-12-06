import { Link } from '@inertiajs/react';
import { AccountNotices } from '../parts/AccountForm';
import { formatTimestamp } from '../parts/format';
import OrganizationNav from '../parts/OrganizationNav';

interface Entry {
    id: number;
    at: string;
    /** `None` when the account is gone. */
    actor: string | null;
    action: string;
    target: string;
    details: Record<string, unknown>;
}

interface Props {
    organization: { id: string; name: string };
    entries: Entry[];
    /** The cursor of the page older than this one; `null` on the oldest page. */
    older: string | null;
    /** `true` on the newest page, the default address. */
    newest: boolean;
}

const ACTIONS: Readonly<Record<string, string>> = {
    'organization.created': 'Created the organization',
    'invitation.sent': 'Invited',
    'invitation.resent': 'Sent a new link to',
    'invitation.revoked': 'Revoked the invitation of',
    'invitation.accepted': 'Accepted the invitation of',
    'member.role_changed': 'Changed the role of',
    'member.removed': 'Removed',
    'member.left': 'Left',
    'tenant.created': 'Created the tenant',
    'tenant.adopted': 'Linked the tenant an earlier attempt made',
    'organization.deleting': 'Deleted the organization',
    'organization.deletion_stopped': 'Stopped the deletion of',
    'organization.lapsed': 'The subscription ended; the teardown is set for',
    'billing.checkout_started': 'Opened Stripe Checkout for',
    'billing.portal_opened': 'Opened the Stripe portal for',
    'billing.subscription_changed': 'Stripe changed the subscription of',
    'billing.subscription_canceled': 'Cancelled the subscription of',
    'billing.payment_failed': 'A payment failed for',
    'billing.payment_recovered': 'A payment succeeded for',
    'billing.quota_set': "Set the plan's limits on the tenant of",
    'billing.suspended': 'Suspended for billing:',
    'billing.resumed': 'Resumed after billing:',
};

function detailsText(details: Record<string, unknown>): string {
    const parts: string[] = [];
    for (const name of ['role', 'from', 'to', 'plan', 'status', 'reason'] as const) {
        const value = details[name];
        if (typeof value === 'string') {
            parts.push(`${name} ${value}`);
        }
    }
    return parts.join(', ');
}

/** What was done in the organization, newest first, one page at a time. */
export default function AuditLog({ organization, entries, older, newest }: Props) {
    const address = `/orgs/${organization.id}/audit-log`;

    return (
        <div className="flex max-w-5xl flex-col gap-8">
            <OrganizationNav id={organization.id} name={organization.name} manager />
            <h1>Audit log</h1>
            <AccountNotices />
            <p className="notice">Every action, newest first, 50 to a page.</p>
            {entries.length === 0 ? (
                <p className="notice" data-state="no-entry">
                    {newest ? 'Nothing is logged yet.' : 'There is nothing older.'}
                </p>
            ) : (
                <div className="overflow-x-auto">
                    <table className="caches">
                        <caption className="sr-only">Audit log</caption>
                        <thead>
                            <tr>
                                <th scope="col">When</th>
                                <th scope="col">Who</th>
                                <th scope="col">What</th>
                                <th scope="col">Whom</th>
                                <th scope="col">Details</th>
                            </tr>
                        </thead>
                        <tbody>
                            {entries.map((entry) => (
                                <tr key={entry.id}>
                                    <th scope="row">{formatTimestamp(entry.at)}</th>
                                    <td>{entry.actor ?? 'A deleted account'}</td>
                                    <td>{ACTIONS[entry.action] ?? entry.action}</td>
                                    <td>
                                        <span className="text-code">{entry.target}</span>
                                    </td>
                                    <td>{detailsText(entry.details)}</td>
                                </tr>
                            ))}
                        </tbody>
                    </table>
                </div>
            )}
            {(!newest || older !== null) && (
                <nav aria-label="Pages" className="font-chrome text-chrome flex gap-4 uppercase">
                    {older !== null && <Link href={`${address}?before=${older}`}>Older</Link>}
                    {!newest && <Link href={address}>Newest</Link>}
                </nav>
            )}
        </div>
    );
}
