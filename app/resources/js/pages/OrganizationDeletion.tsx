import { Form } from '@inertiajs/react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';
import { formatInstant } from '../parts/format';
import OrganizationNav from '../parts/OrganizationNav';

interface Props {
    organization: {
        id: string;
        name: string;
        has_tenant: boolean;
        deleting: boolean;
        /** Unix seconds; `null` unless the organization is deleting with a tenant. */
        delete_after: number | null;
    };
}

/** An owner deletes the organization, with its name typed out. */
export default function OrganizationDeletion({ organization }: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <OrganizationNav id={organization.id} name={organization.name} manager />
            <h1>Delete {organization.name}</h1>
            <AccountNotices />
            {organization.deleting ? (
                <p className="notice" data-state="deleting">
                    This organization is being deleted. Its tenant is suspended.
                    {organization.delete_after !== null &&
                        ` The tenant, its caches and the organization are deleted after ${formatInstant(organization.delete_after)}.`}
                </p>
            ) : (
                <>
                    {organization.has_tenant ? (
                        <p data-state="with-tenant">
                            The organization's tenant on the cache server is suspended at once: nobody can sign in to
                            its caches, and its tokens stop working. 31 days later the tenant, every cache in it and the
                            organization with its members, invitations and audit log are deleted, and nothing can bring
                            them back. Until then the organization's pages say so, and only its home, members and audit
                            log stay open.
                        </p>
                    ) : (
                        <p data-state="without-tenant">
                            The organization has no tenant, so it is deleted at once with its members, invitations and
                            audit log. Nothing can bring it back.
                        </p>
                    )}
                    <Form
                        action={`/orgs/${organization.id}/deletion`}
                        method="post"
                        className="flex flex-col items-start gap-4"
                    >
                        {({ errors, processing }) => (
                            <>
                                <TextField
                                    name="name"
                                    label="The organization's name"
                                    autoComplete="off"
                                    description={`Type ${organization.name} to confirm.`}
                                    error={errors['name']}
                                />
                                <SubmitButton busy={processing}>Delete the organization</SubmitButton>
                            </>
                        )}
                    </Form>
                </>
            )}
        </div>
    );
}
