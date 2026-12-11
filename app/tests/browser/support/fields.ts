import { expect, type Page } from '@playwright/test';

/**
 * Asserts the error the field named `label` shows for itself. The ui-sdk repeats a field error in a
 * live region for screen readers a moment after it shows, so text alone can match two elements.
 */
export async function expectFieldError(page: Page, label: string, message: string | RegExp): Promise<void> {
    const error = page
        .locator('[data-slot=field]')
        .filter({ has: page.getByLabel(label, { exact: true }) })
        .locator('[data-slot=field-error]');
    await expect(error).toBeVisible();
    await expect(error).toHaveText(message);
}
