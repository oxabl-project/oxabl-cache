import { expect, policyTest } from './support/fixtures';
import { PASSWORD, expectNowhere, logIn, verifiedAccount, watchResponses } from './support/accounts';
import { giveCode, logInWithCode, logOut, turnOnTwoFactor } from './support/two_factor';
import { expectFieldError } from './support/fields';

policyTest(
    'an account turns two-factor sign-in on with the QR code, and sees its recovery codes once',
    async ({ page, hostedApp: app }) => {
        await verifiedAccount(page, app);
        const qrAnswers: { type: string | undefined; policy: string | undefined }[] = [];
        page.on('response', (response) => {
            if (new URL(response.url()).pathname === '/account/two-factor/qr.svg') {
                qrAnswers.push({
                    type: response.headers()['content-type'],
                    policy: response.headers()['cache-control'],
                });
            }
        });

        const { authenticator, codes } = await turnOnTwoFactor(page, app);

        expect(qrAnswers).toEqual([{ type: 'image/svg+xml', policy: 'no-store' }]);
        await expect(page.getByText('10 recovery codes are left.')).toBeVisible();
        const watch = watchResponses(page, app);
        await page.goto(`${app.origin}/account`);
        await expect(page.getByText('On: every log-in and confirmation asks for a code')).toBeVisible();
        await page.goto(`${app.origin}/account/two-factor`);
        await expect(page.locator('[data-state=on]')).toBeVisible();
        await page.goto(`${app.origin}/account/two-factor/qr.svg`);
        const secrets: Record<string, string> = { 'the secret': authenticator.secret };
        codes.forEach((code, index) => {
            secrets[`recovery code ${String(index)}`] = code;
        });
        expectNowhere(watch, secrets);
        for (const secret of Object.values(secrets)) {
            expect(app.log()).not.toContain(secret);
        }
    },
);

policyTest(
    'a log-in asks for the code before any session and refuses a wrong one',
    async ({ page, hostedApp: app }) => {
        const email = await verifiedAccount(page, app);
        const { authenticator } = await turnOnTwoFactor(page, app);
        await logOut(page, app);

        await logIn(page, app, email);
        await expect(page).toHaveURL(`${app.origin}/two-factor-challenge`);
        await expect(page.getByRole('heading', { name: 'Two-factor sign-in', level: 1 })).toBeVisible();
        await page.goto(`${app.origin}/account`);
        await expect(page).toHaveURL(`${app.origin}/log-in`);

        await logIn(page, app, email);
        await page.getByLabel('Code', { exact: true }).fill('000000');
        await page.getByRole('button', { name: 'Continue' }).click();
        await expectFieldError(page, 'Code', 'The code is wrong.');
        await expect(page).toHaveURL(`${app.origin}/two-factor-challenge`);
        await giveCode(page, authenticator);
        await expect(page).toHaveURL(`${app.origin}/account`);
    },
);

policyTest('a recovery code logs in once', async ({ page, hostedApp: app }) => {
    const email = await verifiedAccount(page, app);
    const { codes } = await turnOnTwoFactor(page, app);
    await logOut(page, app);

    await logIn(page, app, email);
    await page.getByLabel('Code', { exact: true }).fill(codes[0] ?? '');
    await page.getByRole('button', { name: 'Continue' }).click();
    await expect(page).toHaveURL(`${app.origin}/account`);
    await logOut(page, app);
    await logIn(page, app, email);
    await page.getByLabel('Code', { exact: true }).fill(codes[0] ?? '');
    await page.getByRole('button', { name: 'Continue' }).click();
    await expectFieldError(page, 'Code', 'The code is wrong.');
});

policyTest(
    'a re-authentication asks for the code after the password, then turns two-factor sign-in off',
    async ({ page, hostedApp: app }) => {
        const email = await verifiedAccount(page, app);
        const { authenticator } = await turnOnTwoFactor(page, app);
        await logOut(page, app);
        await logInWithCode(page, app, email, authenticator);

        await page.goto(`${app.origin}/account/two-factor`);
        await expect(page).toHaveURL(`${app.origin}/confirm-password`);
        await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
        await page.getByRole('button', { name: 'Confirm' }).click();
        await expect(page).toHaveURL(`${app.origin}/confirm-password/two-factor`);
        await page.getByLabel('Code', { exact: true }).fill('000000');
        await page.getByRole('button', { name: 'Continue' }).click();
        await expectFieldError(page, 'Code', 'The code is wrong.');
        await expect(page).toHaveURL(`${app.origin}/confirm-password/two-factor`);
        await giveCode(page, authenticator);
        await expect(page).toHaveURL(`${app.origin}/account/two-factor`);
        await expect(page.locator('[data-state=on]')).toBeVisible();
        await page.getByRole('button', { name: 'Turn off' }).click();
        await expect(page.getByText('Two-factor sign-in is off.')).toBeVisible();

        await logOut(page, app);
        await logIn(page, app, email);
        await expect(page).toHaveURL(`${app.origin}/account`);
    },
);

policyTest(
    'an operator without two-factor sign-in gets 403 with the way to turn it on',
    async ({ page, hostedApp: app }) => {
        const email = await verifiedAccount(page, app);
        app.command(['operator:grant', email, '--reason', 'browser test']);

        const response = await page.goto(`${app.origin}/console`);
        expect(response?.status()).toBe(403);
        await expect(page.getByText('Set up two-factor sign-in first')).toBeVisible();
        await page.getByRole('link', { name: 'Set up two-factor sign-in' }).click();
        await expect(page).toHaveURL(`${app.origin}/confirm-password`);
    },
);
