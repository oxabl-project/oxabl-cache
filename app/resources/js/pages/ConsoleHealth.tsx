import { AccountNotices } from '../parts/AccountForm';
import { ConsoleNav, Failed, type Loaded } from '../parts/console';
import DataTable, { type Column } from '../parts/DataTable';
import Facts from '../parts/Facts';
import Panel from '../parts/Panel';

interface Check {
    name: string;
    state: 'ok' | 'problem' | 'unknown';
    message: string;
}

interface Endpoint {
    id: string;
    url: string;
    api_version: string | null;
    status: string;
}

interface Stripe {
    hook_url: string;
    pinned_version: string;
    default_version: string | null;
    endpoints: Endpoint[] | null;
    checks: Check[];
}

interface Props {
    hosted: boolean;
    server: Loaded<{ metadata: string; store: string; gc_leader: boolean }>;
    billing_configured: boolean;
    /** Hosted with billing configured; `null` otherwise. */
    stripe: Stripe | null;
}

const STATE_LABELS: Readonly<Record<Check['state'], string>> = {
    ok: 'OK',
    problem: 'Problem',
    unknown: 'Unknown',
};

const ENDPOINT_COLUMNS: readonly Column<Endpoint>[] = [
    { heading: 'Endpoint', cell: (row) => <span className="text-code">{row.id}</span> },
    { heading: 'Address', cell: (row) => <span className="text-code">{row.url}</span> },
    { heading: 'API version', cell: (row) => row.api_version ?? "the account's default" },
    { heading: 'Status', cell: (row) => row.status },
];

function StripePanel({ stripe }: { stripe: Stripe }) {
    return (
        <>
            <Facts
                rows={[
                    ['Webhook address', <span className="text-code">{stripe.hook_url}</span>],
                    ['The app reads', <span className="text-code">{stripe.pinned_version}</span>],
                    [
                        "The account's default version",
                        stripe.default_version === null ? (
                            'unknown'
                        ) : (
                            <span className="text-code">{stripe.default_version}</span>
                        ),
                    ],
                ]}
            />
            <ul className="flex flex-col gap-2" aria-label="Stripe checks">
                {stripe.checks.map((check) => (
                    <li
                        key={check.name}
                        data-check={check.name}
                        data-state={check.state}
                        className={check.state === 'problem' ? 'notice error' : 'notice'}
                    >
                        {STATE_LABELS[check.state]}: {check.message}
                    </li>
                ))}
            </ul>
            {stripe.endpoints !== null && (
                <DataTable
                    caption="Webhook endpoints"
                    columns={ENDPOINT_COLUMNS}
                    rows={stripe.endpoints}
                    empty="The account has no webhook endpoint."
                    rowKey={(row) => row.id}
                />
            )}
        </>
    );
}

/** The cache server's health and, for the hosted service, what Stripe says of the app's setup. */
export default function ConsoleHealth({ hosted, server, billing_configured, stripe }: Props) {
    return (
        <div className="flex max-w-5xl flex-col gap-8">
            <ConsoleNav />
            <h1>Health</h1>
            <AccountNotices />
            <Panel id="server" title="Cache server">
                {server.status === 'failed' ? (
                    <Failed message={server.message} />
                ) : (
                    <Facts
                        rows={[
                            ['Metadata', server.value.metadata],
                            ['Store', server.value.store],
                            [
                                'Garbage collection',
                                server.value.gc_leader ? 'this server leads it' : 'another server leads it',
                            ],
                        ]}
                    />
                )}
            </Panel>
            {hosted && (
                <Panel id="stripe" title="Stripe">
                    <p className="notice">Read only: the console changes nothing at Stripe.</p>
                    {stripe === null ? (
                        <p className="notice" data-state="stripe-not-configured">
                            {billing_configured
                                ? 'Stripe could not be read.'
                                : 'Billing is not configured on this service, so there is nothing to check at Stripe.'}
                        </p>
                    ) : (
                        <StripePanel stripe={stripe} />
                    )}
                </Panel>
            )}
        </div>
    );
}
