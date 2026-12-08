import { Link } from '@inertiajs/react';
import { usePlace } from './organization';

interface Props {
    id: string;
    name: string;
    /** Whether the viewer is an owner or an admin, who reach the invitations and the audit log. */
    manager: boolean;
}

/**
 * The organization's name and its pages. The caches and the sign-in settings are a full page load:
 * their policy names the organization's identity provider. A tenant admin of the organization's
 * tenant reaches its sign-in settings. Owners and billing reach the billing page. A deleting
 * organization offers no caches, no sign-in settings, no invitations and no billing.
 */
export default function OrganizationNav({ id, name, manager }: Props) {
    const base = `/orgs/${id}`;
    const place = usePlace().organization;
    const deleting = place?.deleting === true;
    const billing = !deleting && (place?.role === 'owner' || place?.role === 'billing');
    const signInSettings = !deleting && place?.sign_in_settings === true;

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
                {signInSettings && (
                    <a className="text-ink-muted hover:text-ink" href={`${base}/settings/sign-in`}>
                        sign-in settings
                    </a>
                )}
                <Link className="text-ink-muted hover:text-ink" href={`${base}/members`}>
                    members
                </Link>
                <Link className="text-ink-muted hover:text-ink" href={`${base}/notices`}>
                    notices
                </Link>
                {billing && (
                    <Link className="text-ink-muted hover:text-ink" href={`${base}/billing`}>
                        billing
                    </Link>
                )}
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
