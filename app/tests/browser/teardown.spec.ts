import { expect, policyTest } from './support/fixtures';
import { PASSWORD, verifiedAccount } from './support/accounts';
import { newOrganization } from './support/organizations';
import { organizationWithTenant } from './support/wizard';

policyTest(
    'an owner deletes an organization without a tenant at once, after confirming and typing its name',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        const id = await newOrganization(page, app, 'Short Lived Works');
        await page.getByRole('link', { name: 'Delete Short Lived Works' }).click();
        await expect(page).toHaveURL(`${app.origin}/confirm-password`);
        await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
        await page.getByRole('button', { name: 'Confirm' }).click();
        await expect(page).toHaveURL(`${app.origin}/orgs/${id}/deletion`);
        await expect(page.locator('[data-state=without-tenant]')).toBeVisible();

        await page.getByLabel("The organization's name").fill('short lived works');
        await page.getByRole('button', { name: 'Delete the organization' }).click();
        await expect(page.getByRole('alert')).toHaveText(
            "Type the organization's name exactly as it is shown to delete it.",
        );
        await page.getByLabel("The organization's name").fill('Short Lived Works');
        await page.getByRole('button', { name: 'Delete the organization' }).click();

        await expect(page).toHaveURL(`${app.origin}/orgs`);
        await expect(page.getByText('Short Lived Works is deleted.')).toBeVisible();
        expect((await page.goto(`${app.origin}/orgs/${id}`))?.status()).toBe(404);
    },
);

policyTest(
    'an owner deletes an organization with a tenant: the tenant is suspended and its cache pages close',
    async ({ page, hostedApp: app, world }) => {
        const id = await organizationWithTenant(page, app, world);
        const base = `${app.origin}/orgs/${id}`;
        await page.goto(`${base}/deletion`);
        await expect(page.locator('[data-state=with-tenant]')).toBeVisible();

        await page.getByLabel("The organization's name").fill('Wizard Works');
        await page.getByRole('button', { name: 'Delete the organization' }).click();

        await expect(page).toHaveURL(base);
        await expect(page.getByText(/^Wizard Works is being deleted\. Its tenant is suspended/u)).toBeVisible();
        await expect(page.locator('[data-state=deleting]')).toContainText('deleted after');
        const nav = page.getByRole('navigation', { name: 'Organization' });
        await expect(nav.getByRole('link', { name: 'caches' })).toHaveCount(0);
        await expect(nav.getByRole('link', { name: 'invitations' })).toHaveCount(0);
        await expect(nav.getByRole('link', { name: 'members' })).toBeVisible();
        await page.goto(`${base}/caches`);
        await expect(page).toHaveURL(base);
        const tenants = await world.tenants();
        expect(tenants.find((tenant) => tenant.name === id)?.status).toBe('suspended');
    },
);

policyTest(
    'owners read the usage the daily job read from the cache server',
    async ({ page, hostedApp: app, world }) => {
        const id = await organizationWithTenant(page, app, world);
        await page.goto(`${app.origin}/orgs/${id}`);
        await expect(page.locator('[data-state=not-read]')).toBeVisible();

        app.command(['usage:read']);

        await page.reload();
        const usage = page.getByRole('region', { name: /^Usage in \d{4}-\d{2}$/u });
        await expect(usage.locator('[data-state=read]')).toContainText('Read from the cache server at');
        await expect(usage.getByText('Requests', { exact: true })).toBeVisible();
        await expect(usage.getByText('Egress', { exact: true })).toBeVisible();
        await expect(usage.getByText('Stored', { exact: true })).toBeVisible();
    },
);
