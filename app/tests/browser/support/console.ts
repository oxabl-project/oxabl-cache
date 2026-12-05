import type { Page } from '@playwright/test';
import { verifiedAccount } from './accounts';
import type { RunningApp } from './app';
import { logInWithCode, logOut, turnOnTwoFactor } from './two_factor';

/**
 * A verified account with two-factor sign-in that the deployer made an operator with `operator:grant`,
 * logged in again with both factors, so no re-authentication is recent. Returns its email.
 */
export async function operatorAccount(page: Page, app: RunningApp): Promise<string> {
    const email = await verifiedAccount(page, app);
    const { authenticator } = await turnOnTwoFactor(page, app);
    app.command(['operator:grant', email, '--reason', 'browser test']);
    await logOut(page, app);
    await logInWithCode(page, app, email, authenticator);
    return email;
}
