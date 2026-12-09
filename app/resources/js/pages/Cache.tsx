import { Link } from '@inertiajs/react';
import { useState } from 'react';
import CacheTomlPanel, { type CacheTomlView } from '../parts/CacheTomlPanel';
import Facts from '../parts/Facts';
import FirstCacheGuide from '../parts/FirstCacheGuide';
import { formatBytes } from '../parts/format';
import { usePlace } from '../parts/organization';
import OwnerPanels, { type SignInView, type VaultView } from '../parts/OwnerPanels';
import Panel, { Gated, NEEDS_TENANT_ADMIN, type PanelState } from '../parts/Panel';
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
    tenant_admin: boolean;
}

interface Props extends TenantPanelData {
    overview: PanelState<Overview>;
    cache_toml: PanelState<CacheTomlView> | null;
    vault: PanelState<VaultView | null> | null;
    join_requests: PanelState<number> | null;
    sign_in: PanelState<SignInView | null>;
    reachable: string[];
}

/**
 * Everything comes with the page, so no panel moves after the first paint. The join requests
 * themselves never do: the owner module reads them once the owner key is unlocked.
 */
export default function Cache({ overview, cache_toml, vault, join_requests, sign_in, reachable, ...tenant }: Props) {
    const [clientIdWithheld, setClientIdWithheld] = useState(false);
    const { base } = usePlace();

    return (
        <div className="flex flex-col gap-8">
            <p>
                <Link href={`${base}/caches`}>Back to all caches</Link>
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
                    <OwnerPanels
                        tenant={overview.value.tenant}
                        cache={overview.value.id}
                        tenantAdmin={overview.value.tenant_admin}
                        rosterVersion={overview.value.roster_version}
                        vault={vault}
                        joinRequests={join_requests}
                        signIn={sign_in}
                        reachable={reachable}
                        now={overview.value.now}
                        onPinsDiffer={setClientIdWithheld}
                    />
                    <Panel id="config" title="Repository file: .oxabl/cache.toml">
                        <Gated
                            state={cache_toml}
                            needs={`${NEEDS_TENANT_ADMIN} The file pins the owner keys, which only a tenant admin can read.`}
                        >
                            {(file) => <CacheTomlPanel file={file} clientIdWithheld={clientIdWithheld} />}
                        </Gated>
                    </Panel>
                    {overview.value.tenant_admin && (
                        <Panel id="next-steps" title="Next steps">
                            <FirstCacheGuide
                                stage={overview.value.roster_version === 0 ? 'no-owner' : 'owned'}
                                settings={`${base}/settings/sign-in`}
                            />
                        </Panel>
                    )}
                    <Panel id="quota" title="Quota and usage">
                        <QuotaFacts cache={overview.value} />
                    </Panel>
                    <TenantPanels data={tenant} now={overview.value.now} />
                </>
            )}
        </div>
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
