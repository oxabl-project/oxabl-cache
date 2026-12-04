import { ROLE_LABELS, type Role } from './organization';

export interface OrganizationRow {
    id: string;
    name: string;
    role: Role;
    has_tenant: boolean;
}

/**
 * The organizations an account is in. Each name opens the organization with a full page load, so
 * the page's policy follows the organization.
 */
export default function OrganizationList({ organizations }: { organizations: OrganizationRow[] }) {
    if (organizations.length === 0) {
        return (
            <p className="notice" data-state="no-organization">
                You are in no organization yet. Make one, or ask an owner or an admin of yours to invite you.
            </p>
        );
    }

    return (
        <div className="overflow-x-auto">
            <table className="caches">
                <caption className="sr-only">Organizations</caption>
                <thead>
                    <tr>
                        <th scope="col">Organization</th>
                        <th scope="col">Your role</th>
                        <th scope="col">Cache sign-in</th>
                    </tr>
                </thead>
                <tbody>
                    {organizations.map((organization) => (
                        <tr key={organization.id}>
                            <th scope="row">
                                <a
                                    href={`/orgs/${organization.id}`}
                                    className="decoration-rule-strong hover:decoration-ink underline underline-offset-4"
                                >
                                    {organization.name}
                                </a>
                            </th>
                            <td>{ROLE_LABELS[organization.role]}</td>
                            <td>{organization.has_tenant ? 'Set up' : 'Not set up yet'}</td>
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    );
}
