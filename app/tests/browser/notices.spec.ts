import { expect, policyTest } from './support/fixtures';
import { verifiedAccount } from './support/accounts';
import { newOrganization } from './support/organizations';

policyTest(
    'an owner turns a kind of notice off for one organization, and cannot turn off a suspension',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        const id = await newOrganization(page, app, 'Notice Works');
        await page.getByRole('navigation', { name: 'Organization' }).getByRole('link', { name: 'notices' }).click();
        await expect(page).toHaveURL(`${app.origin}/orgs/${id}/notices`);
        await expect(page.getByRole('heading', { name: 'Notices', level: 1 })).toBeVisible();

        const joins = page.getByRole('checkbox', { name: 'Join requests' });
        const suspension = page.getByRole('checkbox', { name: 'Suspension' });
        await expect(joins).toBeChecked();
        await expect(suspension).toBeChecked();
        await expect(suspension).toBeDisabled();
        await expect(page.getByText('Owners always get this notice: it cannot be turned off.')).toBeVisible();
        await expect(page.getByRole('checkbox', { name: 'Failed payments' })).toBeChecked();

        await joins.click();
        await expect(joins).not.toBeChecked();
        await page.getByRole('button', { name: 'Save the notices' }).click();
        await expect(page.getByRole('status')).toHaveText('Your notices are saved.');

        await page.reload();
        await expect(page.getByRole('checkbox', { name: 'Join requests' })).not.toBeChecked();
        await expect(page.getByRole('checkbox', { name: 'Expiring tokens' })).toBeChecked();
        await expect(page.getByRole('checkbox', { name: 'Suspension' })).toBeChecked();
    },
);
