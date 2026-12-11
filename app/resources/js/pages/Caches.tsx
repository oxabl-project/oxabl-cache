import { Link, usePage } from '@inertiajs/react';
import FirstCacheGuide from '../parts/FirstCacheGuide';
import { formatInstant } from '../parts/format';
import { noticeOf } from '../parts/notice';
import NewCacheForm from '../parts/NewCacheForm';
import { usePlace } from '../parts/organization';
import Section from '../parts/Panel';
import TakeOwnerScopeButton from '../parts/TakeOwnerScopeButton';
import UsageMeter, { type Quota } from '../parts/UsageMeter';

interface Cache {
    id: string;
    display_name: string;
    scopes: string[];
    epoch: number;
    roster_version: number;
    quota: Quota;
}

interface AdminCache {
    retention_days: number;
    created_at: number;
}

/** A panel's data from the server, or why the server could not give it. */
type Panel<T> = { status: 'ready'; value: T } | { status: 'failed'; message: string };

interface CacheList {
    tenant: string;
    server: string | null;
    tenant_admin: boolean;
    caches: Cache[];
}

interface Props {
    list: Panel<CacheList>;
    admin: Panel<Record<string, AdminCache>> | null;
    pending: Record<string, number>;
}

/** Everything comes with the page, so nothing on it moves after the first paint. */
export default function Caches({ list, admin, pending }: Props) {
    const { base } = usePlace();
    const notice = noticeOf(usePage().flash['notice']);

    return (
        <div className="flex flex-col gap-8">
            <h1>Caches</h1>
            {notice !== null && (
                <p className={notice.kind === 'error' ? 'notice error' : 'notice'} role="alert" data-state="flash">
                    {notice.message}
                </p>
            )}
            {list.status === 'failed' ? (
                <p className="notice error" role="alert">
                    {list.message}
                </p>
            ) : (
                <>
                    <CacheTable list={list.value} admin={admin} pending={pending} />
                    {list.value.tenant_admin && (
                        <p>
                            {/* A full page load: the settings page's policy names the tenant's issuers. */}
                            <a href={`${base}/settings/sign-in`}>Sign-in settings</a>
                        </p>
                    )}
                    {list.value.tenant_admin && (
                        <Section id="new-cache" title="Create a cache">
                            <NewCacheForm tenant={list.value.tenant} />
                        </Section>
                    )}
                    {list.value.tenant_admin && list.value.caches.length === 0 && (
                        <Section id="first-cache" title="Your first cache">
                            <FirstCacheGuide
                                stage="no-cache"
                                settings={`${base}/settings/sign-in`}
                                server={list.value.server}
                                tenant={list.value.tenant}
                            />
                        </Section>
                    )}
                </>
            )}
        </div>
    );
}

function CacheTable({ list, admin, pending }: { list: CacheList } & Omit<Props, 'list'>) {
    const adminRows = admin?.status === 'ready' ? admin.value : null;
    const notices = admin?.status === 'failed' && (
        <p className="notice error" role="alert">
            The tenant's view of its caches could not be read: {admin.message}
        </p>
    );
    if (list.caches.length === 0) {
        return (
            <>
                {notices}
                <p className="notice" data-state="no-cache">
                    This account sees no cache yet.{' '}
                    {list.tenant_admin
                        ? 'Create the first one below.'
                        : 'A tenant admin creates the caches of this tenant, and gives people access to them with an access policy. Ask yours to create one and to let you in.'}
                </p>
            </>
        );
    }

    return (
        <>
            {notices}
            <div className="overflow-x-auto">
                <table className="caches">
                    <caption className="sr-only">Caches</caption>
                    <thead>
                        <tr>
                            <th scope="col">Name</th>
                            <th scope="col">Cache id</th>
                            <th scope="col">Your access</th>
                            <th scope="col">Epoch</th>
                            <th scope="col">Roster</th>
                            <th scope="col">Usage</th>
                            {adminRows && <th scope="col">Retention</th>}
                            {adminRows && <th scope="col">Created</th>}
                        </tr>
                    </thead>
                    <tbody>
                        {list.caches.map((cache) => (
                            <CacheRow
                                key={cache.id}
                                cache={cache}
                                admin={adminRows?.[cache.id]}
                                adminColumns={adminRows !== null}
                                pending={pending[cache.id]}
                            />
                        ))}
                    </tbody>
                </table>
            </div>
        </>
    );
}

function CacheRow({
    cache,
    admin,
    adminColumns,
    pending,
}: {
    cache: Cache;
    admin: AdminCache | undefined;
    adminColumns: boolean;
    pending: number | undefined;
}) {
    const { base } = usePlace();

    return (
        <tr>
            <th scope="row">
                <Link
                    href={`${base}/caches/${cache.id}`}
                    className="underline decoration-rule-strong underline-offset-4 hover:decoration-ink"
                >
                    {cache.display_name}
                </Link>
                {pending !== undefined && pending > 0 && (
                    <span
                        className="badge"
                        data-testid="pending-badge"
                        aria-label={`${String(pending)} pending join requests`}
                    >
                        {pending} pending
                    </span>
                )}
            </th>
            <td>
                <code>{cache.id}</code>
            </td>
            <td>{cache.scopes.length === 0 ? 'none' : cache.scopes.join(', ')}</td>
            <td>{cache.epoch}</td>
            <td>
                {cache.roster_version === 0 ? 'none yet' : `v${String(cache.roster_version)}`}
                {adminColumns && cache.roster_version === 0 && !cache.scopes.includes('cache:admin') && (
                    <TakeOwnerScopeButton cache={cache.id} name={cache.display_name} />
                )}
            </td>
            <td>
                <UsageMeter quota={cache.quota} name={cache.display_name} />
            </td>
            {adminColumns && <td>{admin === undefined ? '' : `${String(admin.retention_days)} days`}</td>}
            {adminColumns && <td>{admin === undefined ? '' : formatInstant(admin.created_at)}</td>}
        </tr>
    );
}
