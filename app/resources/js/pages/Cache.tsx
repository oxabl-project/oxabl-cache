import { Link } from '@inertiajs/react';
import CacheTomlPanel, { type CacheTomlView } from '../parts/CacheTomlPanel';
import Facts from '../parts/Facts';
import { formatBytes, formatInstant } from '../parts/format';
import OwnerPanel from '../parts/OwnerPanel';
import Panel, { Gated, NEEDS_CACHE_ADMIN, NEEDS_TENANT_ADMIN, type PanelState } from '../parts/Panel';
import TenantPanels, { type TenantPanelData } from '../parts/TenantPanels';
import UsageMeter, { type Quota } from '../parts/UsageMeter';

interface Overview {
    server: string;
    tenant: string;
    principal: string;
    id: string;
    display_name: string;
    epoch: number;
    roster_version: number;
    dictionary_version: number;
    store_kind: string;
    quota: Quota;
    now: number;
}

interface Vault {
    version: number;
    updated_at: number;
}

interface Props extends TenantPanelData {
    overview: PanelState<Overview>;
    cache_toml: PanelState<CacheTomlView> | null;
    vault: PanelState<Vault | null> | null;
    join_requests: PanelState<number> | null;
}

/** Everything comes with the page, so no panel moves after the first paint. */
export default function Cache({ overview, cache_toml, vault, join_requests, ...tenant }: Props) {
    return (
        <div className="flex flex-col gap-8">
            <p>
                <Link href="/caches">Back to all caches</Link>
            </p>
            {overview.status === 'failed' ? (
                <>
                    <h1>Cache</h1>
                    <p className="notice error" role="alert">
                        {overview.message}
                    </p>
                </>
            ) : (
                <>
                    <h1>{overview.value.display_name}</h1>
                    <ConnectionPanel cache={overview.value} />
                    <Panel id="owner-vault" title="Owner key">
                        <Gated state={vault} needs={NEEDS_CACHE_ADMIN}>
                            {(stored) =>
                                stored === null ? (
                                    <p className="notice">No owner key vault is stored for this cache yet.</p>
                                ) : (
                                    <p>
                                        A sealed vault is stored: version {stored.version}, saved{' '}
                                        {formatInstant(stored.updated_at)}.
                                    </p>
                                )
                            }
                        </Gated>
                    </Panel>
                    <Panel id="join-requests" title="Join requests" aside={<PendingBadge requests={join_requests} />}>
                        <Gated state={join_requests} needs={NEEDS_CACHE_ADMIN}>
                            {(count) => (
                                <p className={count === 0 ? 'notice' : undefined}>
                                    {count === 0
                                        ? 'No join request is pending.'
                                        : `${String(count)} join ${count === 1 ? 'request is' : 'requests are'} pending.`}
                                </p>
                            )}
                        </Gated>
                    </Panel>
                    <Panel id="config" title="Repository file: .oxabl/cache.toml">
                        <Gated
                            state={cache_toml}
                            needs={`${NEEDS_TENANT_ADMIN} The file pins the owner keys, which only a tenant admin can read.`}
                        >
                            {(file) => <CacheTomlPanel file={file} />}
                        </Gated>
                    </Panel>
                    <Panel id="quota" title="Quota and usage">
                        <QuotaFacts cache={overview.value} />
                    </Panel>
                    <TenantPanels data={tenant} now={overview.value.now} />
                    <OwnerPanel />
                </>
            )}
        </div>
    );
}

function PendingBadge({ requests }: { requests: PanelState<number> | null }) {
    if (requests?.status !== 'ready' || requests.value === 0) {
        return null;
    }

    return (
        <span
            className="badge"
            data-testid="pending-badge"
            aria-label={`${String(requests.value)} pending join requests`}
        >
            {requests.value} pending
        </span>
    );
}

function ConnectionPanel({ cache }: { cache: Overview }) {
    return (
        <Panel id="facts" title="Connection">
            <Facts
                rows={[
                    ['Server URL', <code key="server">{cache.server}</code>],
                    ['Tenant id', <code key="tenant">{cache.tenant}</code>],
                    ['Cache id', <code key="id">{cache.id}</code>],
                    ['Display name', cache.display_name],
                    ['Epoch', String(cache.epoch)],
                    ['Roster version', cache.roster_version === 0 ? 'none yet' : String(cache.roster_version)],
                    ['Dictionary version', String(cache.dictionary_version)],
                    ['Object store', cache.store_kind],
                    ['Signed in as', <code key="principal">{cache.principal}</code>],
                ]}
            />
        </Panel>
    );
}

function QuotaFacts({ cache }: { cache: Overview }) {
    const { quota } = cache;

    return (
        <div className="flex flex-col gap-3">
            {quota.hard_bytes > 0 && <UsageMeter quota={quota} name={cache.display_name} />}
            <Facts
                rows={[
                    ['Hard quota', formatBytes(quota.hard_bytes)],
                    ['Live', formatBytes(quota.live_bytes)],
                    ['Pending', formatBytes(quota.pending_bytes)],
                    ['Stored (billed)', formatBytes(quota.stored_bytes)],
                    ['Reclaimable', formatBytes(quota.reclaimable_bytes)],
                ]}
            />
        </div>
    );
}
