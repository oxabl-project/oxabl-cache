import { Link } from '@inertiajs/react';
import { AccountNotices } from '../parts/AccountForm';
import { ConsoleNav, Failed, type Loaded, type TenantRow, type TenantUsage } from '../parts/console';
import DataTable, { type Column } from '../parts/DataTable';
import { formatBytes } from '../parts/format';

interface Props {
    /** The hosted service: each tenant may belong to an organization. */
    hosted: boolean;
    filter: 'active' | 'suspended' | null;
    tenants: Loaded<{ rows: TenantRow[]; page: number; pages: number; total: number }>;
    usage: Loaded<{ month: string; by_tenant: Record<string, TenantUsage> }>;
}

const COUNT = new Intl.NumberFormat('en');

const FILTERS: readonly { label: string; value: Props['filter'] }[] = [
    { label: 'all', value: null },
    { label: 'active', value: 'active' },
    { label: 'suspended', value: 'suspended' },
];

function limit(bytes: number | null): string {
    return bytes === null ? 'no limit' : formatBytes(bytes);
}

function listAddress(filter: Props['filter'], page: number): string {
    const query = new URLSearchParams();
    if (filter !== null) {
        query.set('status', filter);
    }
    if (page > 1) {
        query.set('page', String(page));
    }
    const text = query.toString();
    return text === '' ? '/console' : `/console?${text}`;
}

/** The cache server's tenants, for the service's operators. */
export default function ConsoleTenants({ hosted, filter, tenants, usage }: Props) {
    const usageOf = (tenant: string): TenantUsage | null =>
        usage.status === 'ready' ? (usage.value.by_tenant[tenant] ?? null) : null;
    const columns: Column<TenantRow>[] = [
        {
            heading: 'Tenant',
            cell: (row) => (
                <Link href={`/console/tenants/${row.id}`}>
                    {row.name} <span className="text-code">{row.id}</span>
                </Link>
            ),
        },
        { heading: 'Status', cell: (row) => <span data-status={row.status}>{row.status}</span> },
        { heading: 'Stored limit', cell: (row) => limit(row.hard_bytes) },
        { heading: 'Egress limit', cell: (row) => limit(row.egress_bytes) },
        {
            heading: 'Stored this month',
            cell: (row) => {
                const used = usageOf(row.id);
                return used === null ? '—' : formatBytes(used.stored_bytes);
            },
        },
        {
            heading: 'Egress this month',
            cell: (row) => {
                const used = usageOf(row.id);
                return used === null ? '—' : formatBytes(used.egress_bytes);
            },
        },
        {
            heading: 'Requests',
            cell: (row) => {
                const used = usageOf(row.id);
                return used === null ? '—' : COUNT.format(used.requests);
            },
        },
        ...(hosted
            ? [
                  {
                      heading: 'Organization',
                      cell: (row: TenantRow) =>
                          row.organization === null ? 'none' : `${row.organization.name} (${row.organization.status})`,
                  },
              ]
            : []),
    ];

    return (
        <div className="flex max-w-7xl flex-col gap-8">
            <ConsoleNav />
            <h1>Tenants</h1>
            <AccountNotices />
            <nav aria-label="Filter by status" className="font-chrome text-chrome flex gap-4 uppercase">
                {FILTERS.map((each) => (
                    <Link
                        key={each.label}
                        className={each.value === filter ? 'text-ink' : 'text-ink-muted hover:text-ink'}
                        aria-current={each.value === filter ? 'page' : undefined}
                        href={listAddress(each.value, 1)}
                    >
                        {each.label}
                    </Link>
                ))}
            </nav>
            {usage.status === 'failed' ? (
                <p className="notice error" data-state="usage-error">
                    {usage.message}
                </p>
            ) : (
                <p className="notice">
                    Usage of {usage.value.month} (UTC), summed over each tenant's caches. Stored is the month's average.
                </p>
            )}
            {tenants.status === 'failed' ? (
                <Failed message={tenants.message} />
            ) : (
                <>
                    <DataTable
                        caption="Tenants"
                        columns={columns}
                        rows={tenants.value.rows}
                        empty="No tenant."
                        rowKey={(row) => row.id}
                    />
                    <p className="notice" data-state="pages">
                        {tenants.value.total} tenants, page {tenants.value.page} of {tenants.value.pages}.{' '}
                        {tenants.value.page > 1 && (
                            <Link href={listAddress(filter, tenants.value.page - 1)}>Previous page</Link>
                        )}{' '}
                        {tenants.value.page < tenants.value.pages && (
                            <Link href={listAddress(filter, tenants.value.page + 1)}>Next page</Link>
                        )}
                    </p>
                </>
            )}
        </div>
    );
}
