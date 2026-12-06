import { verifiedAccount } from './support/accounts';
import { fillAuditLog, fillConsoleAudit } from './support/audit';
import { operatorAccount } from './support/console';
import { expect, policyTest } from './support/fixtures';
import { newOrganization } from './support/organizations';

policyTest(
    'an owner clicks Older to the oldest row of a log with 120 rows, and Newest comes back',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        const id = await newOrganization(page, app, 'Paged Works');
        fillAuditLog(app, id, 119, 'person');
        const rows = page.getByRole('table', { name: 'Audit log' }).locator('tbody tr');
        const older = page.getByRole('link', { name: 'Older', exact: true });
        const newest = page.getByRole('link', { name: 'Newest', exact: true });

        await page.goto(`${app.origin}/orgs/${id}/audit-log`);
        await expect(rows).toHaveCount(50);
        await expect(rows.first()).toContainText('person-118@example.test');
        await expect(newest).toHaveCount(0);

        await older.click();
        await expect(page).toHaveURL(/\/audit-log\?before=\d+$/u);
        await expect(rows).toHaveCount(50);
        await expect(rows.first()).toContainText('person-068@example.test');
        await expect(newest).toBeVisible();

        await older.click();
        await expect(rows).toHaveCount(20);
        await expect(rows.first()).toContainText('person-018@example.test');
        await expect(rows.last()).toContainText('Created the organization');
        await expect(older).toHaveCount(0);

        await newest.click();
        await expect(page).toHaveURL(`${app.origin}/orgs/${id}/audit-log`);
        await expect(rows.first()).toContainText('person-118@example.test');
    },
);

policyTest(
    'an operator clicks Older to the oldest console action on a tenant with 120',
    async ({ page, hostedApp: app, world }) => {
        const tenant = await world.newTenant(`paged-${Date.now().toString(36)}`);
        await operatorAccount(page, app);
        fillConsoleAudit(app, tenant, 120, 'reason');
        const rows = page.getByRole('region', { name: 'Console actions', exact: true }).locator('tbody tr');
        const older = page.getByRole('link', { name: 'Older', exact: true });
        const newest = page.getByRole('link', { name: 'Newest', exact: true });

        await page.goto(`${app.origin}/console/tenants/${tenant}`);
        await expect(rows).toHaveCount(50);
        await expect(rows.first()).toContainText('reason-119');

        await older.click();
        await expect(page).toHaveURL(/\/console\/tenants\/[^?#]+\?before=\d+#actions-title$/u);
        await expect(rows).toHaveCount(50);
        await expect(rows.first()).toContainText('reason-069');

        await older.click();
        await expect(rows).toHaveCount(20);
        await expect(rows.last()).toContainText('reason-000');
        await expect(older).toHaveCount(0);

        await newest.click();
        await expect(page).toHaveURL(`${app.origin}/console/tenants/${tenant}#actions-title`);
        await expect(rows.first()).toContainText('reason-119');
    },
);
