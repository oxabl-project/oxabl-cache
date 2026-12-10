import { Form, Link } from '@inertiajs/react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';
import { ConsoleNav, Failed, type Loaded, ReasonField, type TenantRow, type TenantUsage } from '../parts/console';
import DataTable, { type Column } from '../parts/DataTable';
import Facts from '../parts/Facts';
import { formatBytes, formatInstant } from '../parts/format';
import Panel from '../parts/Panel';

interface Override {
    kind: 'status' | 'limits';
    /** `active` or `suspended` for the status; the limits as JSON. */
    value: string;
    actor: string;
    reason: string;
    at: number;
    /** Billing's state when the operator overrode it; `null` when only an operator ends it. */
    basis: string | null;
}

interface Billing {
    plan: string | null;
    subscription_status: string | null;
    paid_until: number | null;
    over: boolean;
    grace_ends_at: number | null;
    billing_suspended_at: number | null;
    wants_suspended: 'unpaid' | 'ended' | null;
    delete_after: number | null;
    overrides: Override[];
}

interface Action {
    id: number;
    at: number;
    actor: string;
    action: string;
    before: unknown;
    after: unknown;
    reason: string;
}

interface Props {
    id: string;
    hosted: boolean;
    tenant: Loaded<TenantRow>;
    usage: Loaded<{ month: string; usage: TenantUsage }>;
    /** The organization's billing state, when an organization owns the tenant. */
    billing: Billing | null;
    billing_configured: boolean;
    actions: Actions;
}

interface Actions {
    rows: Action[];
    /** The cursor of the page older than this one; `null` on the oldest page. */
    older: string | null;
    /** `true` on the newest page, the default address. */
    newest: boolean;
}

const COUNT = new Intl.NumberFormat('en');

const ACTIONS: Readonly<Record<string, string>> = {
    'tenant.suspended': 'Suspended',
    'tenant.resumed': 'Resumed',
    'tenant.quota_set': 'Set the limits',
    'override.cleared': 'Cleared an override',
    'override.ended': 'Billing ended an override',
};

function limit(bytes: number | null): string {
    return bytes === null ? 'no limit' : formatBytes(bytes);
}

function json(value: unknown): string {
    return JSON.stringify(value);
}

function metricText(name: string, value: number): string {
    if (name === 'stored_byte_days') {
        return `${formatBytes(value)}-days`;
    }
    return name.endsWith('_bytes') ? formatBytes(value) : COUNT.format(value);
}

function TenantFacts({ tenant }: { tenant: TenantRow }) {
    return (
        <Facts
            rows={[
                ['Id', <span className="text-code">{tenant.id}</span>],
                ['Name', tenant.name],
                ['Status', <span data-status={tenant.status}>{tenant.status}</span>],
                ['Created', formatInstant(tenant.created_at)],
                ['Suspended at', tenant.suspended_at === null ? 'not suspended' : formatInstant(tenant.suspended_at)],
                [
                    'Delete hold',
                    tenant.deletable_at === null
                        ? 'none while active'
                        : `a scoped delete waits until ${formatInstant(tenant.deletable_at)}`,
                ],
                ['Stored limit', limit(tenant.hard_bytes)],
                ['Egress limit a month', limit(tenant.egress_bytes)],
                ['Rate', `${tenant.rate} requests a second, burst ${tenant.burst}`],
                ...(tenant.organization === null
                    ? []
                    : [
                          [
                              'Organization',
                              `${tenant.organization.name} (${tenant.organization.id}, ${tenant.organization.status})`,
                          ] as const,
                      ]),
            ]}
        />
    );
}

function StatusForm({ id, tenant, billing }: { id: string; tenant: TenantRow; billing: Billing | null }) {
    const suspend = tenant.status === 'active';
    return (
        <Panel id="status" title={suspend ? 'Suspend' : 'Resume'}>
            <p>
                {suspend
                    ? 'A suspended tenant keeps its data. Nobody can sign in to its caches, and its tokens stop working.'
                    : 'The tenant works again: its members sign in and its tokens work.'}
                {billing !== null &&
                    (suspend
                        ? ' Billing does not resume a tenant an operator suspended.'
                        : billing.wants_suspended !== null
                          ? ' Billing suspends this tenant now; resuming it records an override that billing respects until its state changes.'
                          : '')}
            </p>
            <Form action={`/console/tenants/${id}/status`} method="post" className="flex flex-col items-start gap-4">
                {({ errors, processing }) => (
                    <>
                        <input type="hidden" name="status" value={suspend ? 'suspended' : 'active'} />
                        <ReasonField error={errors['reason']} />
                        <SubmitButton busy={processing}>
                            {suspend ? 'Suspend the tenant' : 'Resume the tenant'}
                        </SubmitButton>
                    </>
                )}
            </Form>
        </Panel>
    );
}

function LimitsForm({ id, tenant, billing }: { id: string; tenant: TenantRow; billing: Billing | null }) {
    const text = (value: number | null): string => (value === null ? '' : String(value));
    return (
        <Panel id="limits" title="Limits">
            <p>
                Bytes, as whole numbers; leave the stored bytes or the egress empty for no limit. A cache without a
                limit of its own follows the tenant&apos;s stored bytes, so a change here applies to it at once; a cache
                with its own limit keeps it, and the tenant&apos;s stored bytes still bound all its caches together.
                {billing?.plan !== null &&
                    billing !== null &&
                    ` Billing sets the ${billing.plan} plan's limits; new limits here record an override that billing respects until the plan changes.`}
            </p>
            <Form action={`/console/tenants/${id}/quota`} method="put" className="flex flex-col items-start gap-4">
                {({ errors, processing }) => (
                    <>
                        <TextField
                            name="hard_bytes"
                            label="Stored bytes"
                            autoComplete="off"
                            required={false}
                            maxLength={20}
                            defaultValue={text(tenant.hard_bytes)}
                            error={errors['hard_bytes']}
                        />
                        <TextField
                            name="egress_bytes"
                            label="Egress bytes a month"
                            autoComplete="off"
                            required={false}
                            maxLength={20}
                            defaultValue={text(tenant.egress_bytes)}
                            error={errors['egress_bytes']}
                        />
                        <TextField
                            name="rate"
                            label="Requests a second"
                            autoComplete="off"
                            maxLength={10}
                            defaultValue={String(tenant.rate)}
                            error={errors['rate']}
                        />
                        <TextField
                            name="burst"
                            label="Burst"
                            autoComplete="off"
                            maxLength={10}
                            defaultValue={String(tenant.burst)}
                            error={errors['burst']}
                        />
                        <ReasonField error={errors['reason']} />
                        <SubmitButton busy={processing}>Set the limits</SubmitButton>
                    </>
                )}
            </Form>
        </Panel>
    );
}

function BillingPanel({ id, billing, configured }: { id: string; billing: Billing; configured: boolean }) {
    return (
        <Panel id="billing" title="Billing">
            {!configured && (
                <p className="notice" data-state="billing-not-configured">
                    Billing is not configured on this service.
                </p>
            )}
            <Facts
                rows={[
                    ['Plan', billing.plan ?? 'none'],
                    ['Subscription', billing.subscription_status ?? 'none'],
                    [
                        billing.over ? 'Ended' : 'Paid until',
                        billing.paid_until === null ? '—' : formatInstant(billing.paid_until),
                    ],
                    ['Grace ends', billing.grace_ends_at === null ? '—' : formatInstant(billing.grace_ends_at)],
                    [
                        'Suspended for billing',
                        billing.billing_suspended_at === null ? 'no' : formatInstant(billing.billing_suspended_at),
                    ],
                    [
                        'Billing asks',
                        billing.wants_suspended === null ? 'active' : `suspended (${billing.wants_suspended})`,
                    ],
                    ['Teardown after', billing.delete_after === null ? '—' : formatInstant(billing.delete_after)],
                ]}
            />
            {billing.overrides.length === 0 ? (
                <p className="notice" data-state="no-override">
                    No override: billing applies its rules to this tenant.
                </p>
            ) : (
                <ul className="flex flex-col gap-4" aria-label="Overrides">
                    {billing.overrides.map((held) => (
                        <li key={held.kind} className="flex flex-col gap-2 border-t pt-4" data-override={held.kind}>
                            <p>
                                {held.kind === 'status'
                                    ? `Billing leaves the status alone: an operator set it ${held.value}.`
                                    : `Billing leaves the limits alone: an operator set ${held.value}.`}{' '}
                                {held.basis === null
                                    ? 'Only an operator ends this override.'
                                    : `It ends when billing's state leaves ${held.basis}.`}
                            </p>
                            <p className="notice">
                                {held.actor}, {formatInstant(held.at)}: {held.reason}
                            </p>
                            <Form
                                action={`/console/tenants/${id}/overrides/${held.kind}`}
                                method="delete"
                                className="flex flex-col items-start gap-4"
                            >
                                {({ errors, processing }) => (
                                    <>
                                        <ReasonField error={errors['reason']} />
                                        <SubmitButton busy={processing}>Clear the override</SubmitButton>
                                    </>
                                )}
                            </Form>
                        </li>
                    ))}
                </ul>
            )}
        </Panel>
    );
}

/** One tenant: its state, its usage, its billing, and what operators did to it. */
export default function ConsoleTenant({ id, tenant, usage, billing, billing_configured, actions }: Props) {
    const name = tenant.status === 'ready' ? tenant.value.name : id;
    const columns: Column<Action>[] = [
        { heading: 'When', cell: (row) => formatInstant(row.at) },
        { heading: 'Who', cell: (row) => row.actor },
        { heading: 'What', cell: (row) => ACTIONS[row.action] ?? row.action },
        {
            heading: 'Before, after',
            cell: (row) => (
                <span className="text-code">
                    {json(row.before)} → {json(row.after)}
                </span>
            ),
        },
        { heading: 'Reason', cell: (row) => row.reason },
    ];

    return (
        <div className="flex max-w-5xl flex-col gap-8">
            <ConsoleNav />
            <h1>{name}</h1>
            <AccountNotices />
            <Panel id="tenant" title="Tenant">
                {tenant.status === 'failed' ? (
                    <Failed message={tenant.message} />
                ) : (
                    <TenantFacts tenant={tenant.value} />
                )}
            </Panel>
            {tenant.status === 'ready' && (
                <>
                    <StatusForm id={id} tenant={tenant.value} billing={billing} />
                    <LimitsForm id={id} tenant={tenant.value} billing={billing} />
                </>
            )}
            <Panel id="usage" title="Usage this month">
                {usage.status === 'failed' ? (
                    <Failed message={usage.message} />
                ) : Object.keys(usage.value.usage.metrics).length === 0 ? (
                    <p className="notice" data-state="no-usage">
                        No usage in {usage.value.month}.
                    </p>
                ) : (
                    <Facts
                        rows={Object.entries(usage.value.usage.metrics).map(
                            ([metric, value]) => [metric, metricText(metric, value)] as const,
                        )}
                    />
                )}
            </Panel>
            {billing !== null && <BillingPanel id={id} billing={billing} configured={billing_configured} />}
            <Panel id="actions" title="Console actions">
                <DataTable
                    caption="Console actions"
                    columns={columns}
                    rows={actions.rows}
                    empty={
                        actions.newest
                            ? 'No operator has acted on this tenant from the console.'
                            : 'There is nothing older.'
                    }
                    rowKey={(row) => String(row.id)}
                />
                {(!actions.newest || actions.older !== null) && (
                    <nav aria-label="Pages" className="font-chrome text-chrome flex gap-4 uppercase">
                        {actions.older !== null && (
                            <Link href={`/console/tenants/${id}?before=${actions.older}#actions-title`}>Older</Link>
                        )}
                        {!actions.newest && <Link href={`/console/tenants/${id}#actions-title`}>Newest</Link>}
                    </nav>
                )}
            </Panel>
        </div>
    );
}
