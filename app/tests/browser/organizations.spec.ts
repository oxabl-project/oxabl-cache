import { expect, policyTest } from './support/fixtures';
import { expectNowhere, mailedLink, newEmail, verifiedAccount, watchResponses } from './support/accounts';
import { invite, newOrganization } from './support/organizations';
import { expectFieldError } from './support/fields';

policyTest(
    'an owner invites a second account, which joins through the mailed link whose token stays out of every page',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        const id = await newOrganization(page, app, 'Example Works');
        await expect(page.getByText('The identity provider is not set up yet')).toBeVisible();
        const invited = newEmail();
        await invite(page, app, id, invited, 'admin');
        await expect(page.getByRole('row', { name: new RegExp(invited, 'u') })).toContainText('Admin');
        const link = await mailedLink(app, 'invitations');
        const token = new URL(link).pathname.split('/').at(-1) ?? '';

        await page.goto(`${app.origin}/account`);
        await page.getByRole('button', { name: 'Log out' }).click();
        await expect(page).toHaveURL(`${app.origin}/log-in`);
        await verifiedAccount(page, app, invited);
        const watch = watchResponses(page, app);
        await page.goto(link);

        await expect(page).toHaveURL(`${app.origin}/invitation`);
        await expect(page.getByText('invites you to join Example Works as admin.')).toBeVisible();
        await page.getByRole('button', { name: 'Accept the invitation' }).click();
        await expect(page).toHaveURL(`${app.origin}/orgs/${id}`);
        await expect(page.getByText('You joined Example Works as admin.')).toBeVisible();
        await page.getByRole('navigation', { name: 'Organization' }).getByRole('link', { name: 'members' }).click();
        await expect(page.getByRole('heading', { name: 'Members', level: 1 })).toBeVisible();
        await expect(page.getByRole('row', { name: new RegExp(invited, 'u') })).toContainText('(you)');
        await expect(page.getByText('They grant nothing on the cache server')).toBeVisible();

        expectNowhere(watch, { 'the invitation token': token });
        const after = watch.addresses.filter((address) => address !== link);
        expect(after.filter((address) => address.includes(token))).toEqual([]);
    },
);

policyTest(
    'a name the rule refuses is a field error that states the rule, and nothing is made',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        await page.goto(`${app.origin}/orgs/create`);
        await page.getByLabel('Name').fill('Acme/ci');
        await page.getByRole('button', { name: 'Create the organization' }).click();

        await expect(page).toHaveURL(`${app.origin}/orgs/create`);
        await expectFieldError(page, 'Name', /^Use 1 to 64 characters: ASCII letters, digits, spaces/u);
        await page.goto(`${app.origin}/orgs`);
        await expect(page.getByText('You are in no organization yet.')).toBeVisible();

        await newOrganization(page, app, "O'Brien & Sons, Ltd.");
    },
);

policyTest('an invitation opened by another account names only its email', async ({ page, hostedApp: app }) => {
    await verifiedAccount(page, app);
    const id = await newOrganization(page, app, 'Quiet Works');
    const invited = newEmail();
    await invite(page, app, id, invited, 'member');
    const link = await mailedLink(app, 'invitations');

    await page.goto(`${app.origin}/account`);
    await page.getByRole('button', { name: 'Log out' }).click();
    await expect(page).toHaveURL(`${app.origin}/log-in`);
    await verifiedAccount(page, app);
    await page.goto(link);

    await expect(page.getByRole('alert')).toContainText(`This invitation is for ${invited}`);
    await expect(page.getByText('Quiet Works')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Accept the invitation' })).toHaveCount(0);
});

policyTest(
    'a person in several organizations picks one, and entering it is a full page load',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        const first = await newOrganization(page, app, 'First Works');
        await page.goto(`${app.origin}/orgs`);
        await expect(page).toHaveURL(`${app.origin}/orgs/${first}`);
        await newOrganization(page, app, 'Second Works');
        await page
            .getByRole('navigation', { name: 'Primary navigation' })
            .getByRole('link', { name: 'organizations' })
            .click();
        await expect(page.getByRole('heading', { name: 'Organizations', level: 1 })).toBeVisible();
        const documents: string[] = [];
        page.on('response', (response) => {
            if (response.request().resourceType() === 'document') {
                documents.push(new URL(response.url()).pathname);
            }
        });

        await page.getByRole('link', { name: 'First Works' }).click();

        await expect(page.getByRole('heading', { name: 'First Works', level: 1 })).toBeVisible();
        expect(documents).toEqual([`/orgs/${first}`]);
    },
);

policyTest(
    'an organization without a tenant says on its cache pages that the identity provider is not set up',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        const id = await newOrganization(page, app, 'Unset Works');

        await page.goto(`${app.origin}/orgs/${id}/caches`);

        await expect(page).toHaveURL(`${app.origin}/orgs/${id}/sign-in`);
        await expect(page.getByRole('heading', { name: 'The identity provider is not set up yet' })).toBeVisible();
        await expect(page.getByText('An owner of the organization sets it up.')).toBeVisible();
        await expect(page.getByRole('button', { name: 'Sign in' })).toHaveCount(0);
    },
);
