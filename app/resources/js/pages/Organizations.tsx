import { Link } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { AccountNotices } from '../parts/AccountForm';
import OrganizationList, { type OrganizationRow } from '../parts/OrganizationList';

interface Props {
    organizations: OrganizationRow[];
}

/** The account's organizations, for a person in several or in none. */
export default function Organizations({ organizations }: Props) {
    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <h1>Organizations</h1>
            <AccountNotices />
            <OrganizationList organizations={organizations} />
            <p>
                <Button render={<Link href="/orgs/create" />}>New organization</Button>
            </p>
        </div>
    );
}
