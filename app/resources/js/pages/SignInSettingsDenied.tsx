import { usePlace } from '../parts/organization';

/** The sign-in settings for someone whose cache session is not a tenant administrator's. */
export default function SignInSettingsDenied({ tenant }: { tenant: string | null }) {
    const { base } = usePlace();
    const query = tenant === null ? '' : `&tenant=${encodeURIComponent(tenant)}`;

    return (
        <div className="flex max-w-2xl flex-col gap-4" data-state="needs-tenant-admin">
            <h1>Sign-in settings</h1>
            <p className="notice">
                The sign-in settings are for tenant administrators. Your cache session is not one: sign in to the caches
                as a tenant administrator to open them.
            </p>
            <p>
                <a href={`${base}/sign-in?reason=tenant_admin${query}`}>Sign in as a tenant administrator</a>
            </p>
        </div>
    );
}
