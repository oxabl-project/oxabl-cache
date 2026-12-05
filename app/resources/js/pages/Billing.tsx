import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Checkbox, CheckboxIndicator } from '@ui-sdk/react/checkbox';
import { useState } from 'react';
import { AccountNotices } from '../parts/AccountForm';
import Facts from '../parts/Facts';
import { formatBytes, formatInstant } from '../parts/format';
import OrganizationNav from '../parts/OrganizationNav';
import Panel from '../parts/Panel';

interface Plan {
    name: string;
    title: string;
    price_label: string | null;
    hard_bytes: number;
    egress_bytes: number;
    current: boolean;
    /** The plan stores less than the organization stores now. */
    below_usage: boolean;
}

interface Props {
    organization: {
        id: string;
        name: string;
        has_tenant: boolean;
        /** The subscription ended: the organization is deleted at `delete_after` unless a new one starts. */
        lapsed: boolean;
        delete_after: number | null;
    };
    configured: boolean;
    /** The plan the tenant has now; `null` when the service has no plans. */
    plan: Plan | null;
    /** The plans people pay for. */
    plans: Plan[];
    subscription: {
        /** Stripe's status, such as `active`; `null` without a subscription. */
        status: string | null;
        /** Paid for, or being paid for: a plan change goes through the portal. */
        live: boolean;
        /** It ended, and its paid period is over. */
        over: boolean;
        paid_until: number | null;
        grace_ends_at: number | null;
        /** The service suspended the tenant for billing. */
        suspended: boolean;
    };
    has_customer: boolean;
    /** An owner, who also reaches the invitations and the audit log. */
    manager: boolean;
    usage: { month: string; read_at: number; stored_byte_days: number; stored_bytes: number } | null;
    /** Back from Stripe: `done` or `canceled`. */
    checkout: 'done' | 'canceled' | null;
}

const STATUS_LABELS: Readonly<Record<string, string>> = {
    active: 'Active',
    trialing: 'Trial',
    past_due: 'Payment due',
    unpaid: 'Unpaid',
    incomplete: 'Waiting for the first payment',
    incomplete_expired: 'Ended before the first payment',
    canceled: 'Cancelled',
    paused: 'Paused',
};

function PlanChoice({ organization, plan, live }: { organization: string; plan: Plan; live: boolean }) {
    const [agreed, setAgreed] = useState(false);
    const [busy, setBusy] = useState(false);
    const choose = (): void => {
        setBusy(true);
        router.post(
            `/orgs/${organization}/billing/plan`,
            { plan: plan.name, ...(agreed ? { below_usage: '1' } : {}) },
            { preserveScroll: true, onFinish: () => setBusy(false) },
        );
    };

    return (
        <li className="flex flex-col gap-2 border-t pt-4" data-plan={plan.name}>
            <Facts
                rows={[
                    ['Plan', plan.title],
                    ['Price', plan.price_label ?? 'Set in Stripe'],
                    ['Stored', formatBytes(plan.hard_bytes)],
                    ['Egress a month', `${formatBytes(plan.egress_bytes)}, fair use`],
                ]}
            />
            {plan.current ? (
                <p className="notice" data-state="current">
                    The organization's plan.
                </p>
            ) : (
                <>
                    {plan.below_usage && (
                        <>
                            <p className="notice error" data-state="below-usage">
                                This plan stores less than the organization stores now. Its quota applies at once:
                                writes to the caches fail until the stored bytes drop below it.
                            </p>
                            <label className="flex items-center gap-3">
                                <Checkbox
                                    checked={agreed}
                                    disabled={busy}
                                    onCheckedChange={(checked) => setAgreed(checked === true)}
                                >
                                    <CheckboxIndicator aria-hidden="true" />
                                </Checkbox>
                                I understand that writes fail on this plan until usage drops
                            </label>
                        </>
                    )}
                    <div>
                        <Button data-variant="solid" disabled={busy || (plan.below_usage && !agreed)} onClick={choose}>
                            {live ? `Change to ${plan.title}` : `Choose ${plan.title}`}
                        </Button>
                    </div>
                </>
            )}
        </li>
    );
}

/** The organization's plan, subscription and usage, for owners and billing. */
export default function Billing({
    organization,
    configured,
    plan,
    plans,
    subscription,
    has_customer,
    manager,
    usage,
    checkout,
}: Props) {
    const [opening, setOpening] = useState(false);
    const openPortal = (): void => {
        setOpening(true);
        router.post(`/orgs/${organization.id}/billing/portal`, {}, { onFinish: () => setOpening(false) });
    };

    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <OrganizationNav id={organization.id} name={organization.name} manager={manager} />
            <h1>Billing</h1>
            <AccountNotices />
            {checkout === 'done' && (
                <p className="notice" data-state="checkout-done">
                    Stripe took the order. The plan here changes as soon as Stripe confirms it, usually within a minute.
                </p>
            )}
            {checkout === 'canceled' && (
                <p className="notice" data-state="checkout-canceled">
                    The checkout was cancelled. Nothing changed.
                </p>
            )}
            {!configured && (
                <p className="notice" data-state="not-configured">
                    Billing is not configured on this service, so no plan can be chosen here.
                </p>
            )}
            {organization.lapsed && (
                <p className="notice error" data-state="lapsed">
                    The subscription ended, so the organization's tenant is suspended.
                    {organization.delete_after !== null &&
                        ` The tenant, its caches and the organization are deleted after ${formatInstant(organization.delete_after)}, unless a new subscription starts before.`}
                </p>
            )}
            {!organization.lapsed && subscription.suspended && (
                <p className="notice error" data-state="suspended">
                    The organization's tenant is suspended for billing: nobody can sign in to its caches. It is resumed
                    once a payment succeeds.
                </p>
            )}
            {subscription.grace_ends_at !== null && !subscription.suspended && (
                <p className="notice error" data-state="grace">
                    A payment failed. If no payment succeeds by {formatInstant(subscription.grace_ends_at)}, the
                    organization's tenant is suspended. Check the payment method in the Stripe portal.
                </p>
            )}
            {plan !== null && (
                <Panel id="plan" title="Plan">
                    <Facts
                        rows={[
                            ['Plan', plan.title],
                            ['Price', plan.price_label ?? 'Free'],
                            ['Stored', formatBytes(plan.hard_bytes)],
                            ['Egress a month', `${formatBytes(plan.egress_bytes)}, fair use`],
                            [
                                'Subscription',
                                subscription.status === null
                                    ? 'None'
                                    : (STATUS_LABELS[subscription.status] ?? subscription.status),
                            ],
                            ...(subscription.paid_until !== null && !subscription.over
                                ? [
                                      [
                                          subscription.status === 'canceled' ? 'Ends' : 'Paid until',
                                          formatInstant(subscription.paid_until),
                                      ] as const,
                                  ]
                                : []),
                        ]}
                    />
                </Panel>
            )}
            {organization.has_tenant && (
                <Panel id="usage" title="Usage against the plan">
                    {usage === null ? (
                        <p className="notice" data-state="not-read">
                            Not read yet this month. The service reads it from the cache server once a day.
                        </p>
                    ) : (
                        <p data-state="read">
                            In {usage.month} the tenant stored {formatBytes(usage.stored_bytes)} on average
                            {plan !== null && `, of the plan's ${formatBytes(plan.hard_bytes)}`}. Read at{' '}
                            {formatInstant(usage.read_at)}.
                        </p>
                    )}
                </Panel>
            )}
            {configured && plans.length > 0 && (
                <Panel id="plans" title="Change the plan">
                    <p className="notice">
                        {subscription.live
                            ? 'Stripe’s portal confirms the change and its price; the new quota applies once Stripe confirms it.'
                            : 'Stripe Checkout takes the payment; the plan applies once Stripe confirms it.'}
                    </p>
                    <ul className="flex flex-col gap-4" aria-label="Plans">
                        {plans.map((each) => (
                            <PlanChoice
                                key={each.name}
                                organization={organization.id}
                                plan={each}
                                live={subscription.live}
                            />
                        ))}
                    </ul>
                </Panel>
            )}
            {configured && has_customer && (
                <Panel id="portal" title="Payment and invoices">
                    <p>The payment method, the invoices and cancelling are in Stripe’s customer portal.</p>
                    <div>
                        <Button data-variant="outline" disabled={opening} onClick={openPortal}>
                            Open the Stripe portal
                        </Button>
                    </div>
                </Panel>
            )}
        </div>
    );
}
