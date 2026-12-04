import { Link } from '@inertiajs/react';
import { usePlace } from './organization';

interface Props {
    id: string;
    name: string;
    /** Whether the viewer is an owner or an admin, who reach the invitations and the audit log. */
    manager: boolean;
}

/**
 * The organization's name and its pages. The caches are a full page load: their policy names the
 * organization's identity provider. A deleting organization offers no caches and no invitations.
 */
export default function OrganizationNav({ id, name, manager }: Props) {
    const base = `/orgs/${id}`;
    const deleting = usePlace().organization?.deleting === true;

    return (
        <div className="flex flex-col gap-3">
            <p className="notice">
                <Link href="/orgs">Organizations</Link> / {name}
                {deleting && ' (being deleted)'}
            </p>
            <nav aria-label="Organization" className="font-chrome text-chrome flex flex-wrap gap-4 uppercase">
                <Link className="text-ink-muted hover:text-ink" href={base}>
                    home
                </Link>
                {!deleting && (
                    <a className="text-ink-muted hover:text-ink" href={`${base}/caches`}>
                        caches
                    </a>
                )}
                <Link className="text-ink-muted hover:text-ink" href={`${base}/members`}>
                    members
                </Link>
                <Link className="text-ink-muted hover:text-ink" href={`${base}/notices`}>
                    notices
                </Link>
                {manager && (
                    <>
                        {!deleting && (
                            <Link className="text-ink-muted hover:text-ink" href={`${base}/invitations`}>
                                invitations
                            </Link>
                        )}
                        <Link className="text-ink-muted hover:text-ink" href={`${base}/audit-log`}>
                            audit log
                        </Link>
                    </>
                )}
            </nav>
        </div>
    );
}
