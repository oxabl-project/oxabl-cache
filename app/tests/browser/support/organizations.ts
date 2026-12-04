import { expect, type Page } from '@playwright/test';
import type { RunningApp } from './app';

/** Makes an organization from the list page and returns its public id, once its home page shows. */
export async function newOrganization(page: Page, app: RunningApp, name: string): Promise<string> {
    await page.goto(`${app.origin}/orgs/create`);
    await page.getByLabel('Name').fill(name);
    await page.getByRole('button', { name: 'Create the organization' }).click();
    await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible();
    const id = /\/orgs\/(o_[0-9a-z]{26})$/u.exec(new URL(page.url()).pathname)?.[1];
    expect(id, 'the organization page address').toBeDefined();
    return id ?? '';
}

/** Invites `email` with `role` from the organization's invitations page. */
export async function invite(page: Page, app: RunningApp, id: string, email: string, role: string): Promise<void> {
    await page.goto(`${app.origin}/orgs/${id}/invitations`);
    await page.getByLabel('Email').fill(email);
    await page.getByLabel('Role').selectOption(role);
    await page.getByRole('button', { name: 'Send the invitation' }).click();
    await expect(page.getByText(`An invitation is on its way to ${email}.`)).toBeVisible();
}
