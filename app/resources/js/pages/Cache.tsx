import { Link, router, usePage } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { useState } from 'react';
import CacheTomlPanel, { type CacheTomlView } from '../parts/CacheTomlPanel';
import Facts from '../parts/Facts';
import FirstCacheGuide from '../parts/FirstCacheGuide';
import { noticeOf } from '../parts/notice';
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
                                server={overview.value.server}
                                tenant={overview.value.tenant}
                            />
                        </Panel>
                    )}
                    <Panel id="quota" title="Quota and usage">
                        <QuotaFacts cache={overview.value} />
                        {overview.value.tenant_admin && <OwnQuotaForm cache={overview.value} />}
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
                    [
                        'Hard quota',
                        <span
                            key="hard"
                            data-quota-source={
                                quota.own_hard_bytes === null || quota.own_hard_bytes > quota.hard_bytes
                                    ? 'tenant'
                                    : 'own'
                            }
                        >
                            {formatBytes(quota.hard_bytes)},{' '}
                            {quota.own_hard_bytes === null
                                ? "the tenant's: it follows the tenant's quota"
                                : quota.own_hard_bytes > quota.hard_bytes
                                  ? `the tenant's, which is below this cache's own limit of ${formatBytes(quota.own_hard_bytes)}`
                                  : "this cache's own limit"}
                        </span>,
                    ],
                    ['Live', formatBytes(quota.live_bytes)],
                    ['Pending', formatBytes(quota.pending_bytes)],
                    ['Stored (billed)', formatBytes(quota.stored_bytes)],
                    ['Reclaimable', formatBytes(quota.reclaimable_bytes)],
                ]}
            />
        </div>
    );
}

/**
 * A tenant admin gives the cache its own hard quota, at most the tenant's, or lets it follow the
 * tenant's again. The cache server checks the bound and says the tenant's quota when it refuses.
 */
function OwnQuotaForm({ cache }: { cache: Overview }) {
    const { base } = usePlace();
    const notice = noticeOf(usePage().flash['notice']);
    const own = cache.quota.own_hard_bytes;
    const [gib, setGib] = useState(own === null ? '' : String(Math.round((own / 2 ** 30) * 1000) / 1000));
    const [busy, setBusy] = useState(false);
    const path = `${base}/caches/${encodeURIComponent(cache.id)}/quota`;
    const save = (): void => {
        setBusy(true);
        router.put(path, { gib: gib.trim() }, { onFinish: () => setBusy(false) });
    };
    const follow = (): void => {
        setBusy(true);
        router.delete(path, { onFinish: () => setBusy(false) });
    };

    return (
        <div
            role="group"
            aria-labelledby="own-quota"
            className="flex max-w-2xl flex-col items-start gap-3 border-t pt-6"
        >
            <h3 id="own-quota" className="text-body">
                This cache&apos;s limit
            </h3>
            <p>
                A cache without a limit of its own follows the tenant&apos;s hard quota: a plan change or an
                operator&apos;s edit applies to it at once. Give it a limit of its own, at most the tenant&apos;s, to
                keep it smaller. When the tenant&apos;s quota is later lowered below that limit, the tenant&apos;s is in
                force until it rises above it again. The tenant&apos;s quota also bounds all the tenant&apos;s caches
                together.
            </p>
            {notice?.kind === 'error' ? (
                <p className="notice error" role="alert">
                    {notice.message}
                </p>
            ) : (
                <p className="notice min-h-[1.75rem]" role="status">
                    {notice?.message ?? ''}
                </p>
            )}
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Own limit in GiB</FieldLabel>
                <Input
                    value={gib}
                    onValueChange={(value) => setGib(value)}
                    inputMode="decimal"
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={16}
                />
                <FieldDescription className="notice text-code">
                    Such as 50 or 0.5; at most three decimals.
                </FieldDescription>
            </Field>
            <div className="flex flex-wrap gap-4">
                <Button data-variant="solid" disabled={busy || gib.trim() === ''} onClick={save}>
                    Set this cache&apos;s limit
                </Button>
                {own !== null && (
                    <Button disabled={busy} onClick={follow}>
                        Follow the tenant&apos;s quota
                    </Button>
                )}
            </div>
        </div>
    );
}
