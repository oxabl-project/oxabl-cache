import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Checkbox, CheckboxIndicator } from '@ui-sdk/react/checkbox';
import { useState } from 'react';
import { AccountNotices } from '../parts/AccountForm';
import { ROLE_LABELS, type Role } from '../parts/organization';
import OrganizationNav from '../parts/OrganizationNav';

type NoticeKind =
    | 'join_request'
    | 'token_expiring'
    | 'quota_warning'
    | 'quota_full'
    | 'tenant_suspended'
    | 'admin_bound'
    | 'payment_failed';

interface KindRow {
    kind: NoticeKind;
    enabled: boolean;
    can_turn_off: boolean;
    /** Whether the service mails this kind yet. */
    sent: boolean;
}

interface Props {
    organization: { id: string; name: string };
    role: Role;
    kinds: KindRow[];
    /** Whether the viewer is an owner or an admin, who reach the invitations and the audit log. */
    manager: boolean;
}

const KINDS: Readonly<Record<NoticeKind, { label: string; when: string }>> = {
    join_request: { label: 'Join requests', when: 'Someone asks to join a cache of the organization.' },
    token_expiring: { label: 'Expiring tokens', when: 'An API token expires in 14 days, and again in 3 days.' },
    quota_warning: {
        label: 'Quota nearly full',
        when: "A cache, or the organization's storage, reaches the cache server's warning level of its quota.",
    },
    quota_full: { label: 'Quota full', when: "A cache, or the organization's storage, is full: writes to it fail." },
    tenant_suspended: { label: 'Suspension', when: 'The cache server suspends the organization.' },
    admin_bound: {
        label: 'New tenant administrators',
        when: 'Someone becomes a tenant administrator of the organization on the cache server.',
    },
    payment_failed: { label: 'Failed payments', when: 'A payment of the organization fails.' },
};

/** The account's own notices in this organization: each kind its role gets, on unless turned off. */
export default function Notices({ organization, role, kinds, manager }: Props) {
    const [enabled, setEnabled] = useState<ReadonlySet<NoticeKind>>(
        () => new Set(kinds.filter((row) => row.enabled).map((row) => row.kind)),
    );
    const [busy, setBusy] = useState(false);
    const toggle = (kind: NoticeKind, on: boolean): void => {
        setEnabled((current) => {
            const next = new Set(current);
            if (on) {
                next.add(kind);
            } else {
                next.delete(kind);
            }
            return next;
        });
    };
    const save = (): void => {
        setBusy(true);
        router.put(
            `/orgs/${organization.id}/notices`,
            { enabled: [...enabled] },
            { preserveScroll: true, onFinish: () => setBusy(false) },
        );
    };

    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <OrganizationNav id={organization.id} name={organization.name} manager={manager} />
            <h1>Notices</h1>
            <AccountNotices />
            {kinds.length === 0 ? (
                <p className="notice" data-state="no-notice">
                    As a {ROLE_LABELS[role].toLowerCase()}, you get no notices of this organization by mail. Owners,
                    admins and billing get them, each for their role.
                </p>
            ) : (
                <>
                    <p className="notice">
                        The mails you get about {organization.name} as {ROLE_LABELS[role].toLowerCase()}, one for each
                        event. These choices are yours, for this organization only.
                    </p>
                    <ul className="flex flex-col gap-4" aria-label="Notices by mail">
                        {kinds.map((row) => (
                            <li key={row.kind} className="flex flex-col gap-1">
                                <label className="flex items-center gap-3" data-notice={row.kind}>
                                    <Checkbox
                                        checked={enabled.has(row.kind)}
                                        disabled={busy || !row.can_turn_off}
                                        onCheckedChange={(checked) => toggle(row.kind, checked === true)}
                                    >
                                        <CheckboxIndicator aria-hidden="true" />
                                    </Checkbox>
                                    {KINDS[row.kind].label}
                                </label>
                                <p className="notice">
                                    {KINDS[row.kind].when}
                                    {!row.can_turn_off && ' Owners always get this notice: it cannot be turned off.'}
                                    {!row.sent && ' Not sent yet: it comes with billing.'}
                                </p>
                            </li>
                        ))}
                    </ul>
                    <div>
                        <Button data-variant="solid" disabled={busy} onClick={save}>
                            Save the notices
                        </Button>
                    </div>
                </>
            )}
        </div>
    );
}
