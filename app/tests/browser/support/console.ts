import type { Page } from '@playwright/test';
import { verifiedAccount } from './accounts';
import type { RunningApp } from './app';

/** A verified account that the deployer made an operator with `operator:grant`. Returns its email. */
export async function operatorAccount(page: Page, app: RunningApp): Promise<string> {
    const email = await verifiedAccount(page, app);
    app.command(['operator:grant', email, '--reason', 'browser test']);
    return email;
}
