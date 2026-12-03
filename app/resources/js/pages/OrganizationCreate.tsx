import { Form } from '@inertiajs/react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';

/** A new organization, with the account as its owner. */
export default function OrganizationCreate() {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>New organization</h1>
            <AccountNotices />
            <p>
                You become its owner. Its caches need an identity provider for sign-in, which an owner or an admin sets
                up next.
            </p>
            <Form action="/orgs" method="post" className="flex flex-col items-start gap-4">
                {({ errors, processing }) => (
                    <>
                        <TextField
                            name="name"
                            label="Name"
                            autoComplete="organization"
                            description="Up to 100 characters. Members and invited people see it."
                            error={errors['name']}
                        />
                        <SubmitButton busy={processing}>Create the organization</SubmitButton>
                    </>
                )}
            </Form>
        </div>
    );
}
