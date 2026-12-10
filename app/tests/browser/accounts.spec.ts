import { randomInt } from 'node:crypto';
import { expect, policyTest } from './support/fixtures';
import {
    PASSWORD,
    expectNowhere,
    logIn,
    mailedLink,
    newEmail,
    signUp,
    verifiedAccount,
    watchResponses,
} from './support/accounts';

policyTest('a person signs up, verifies the email and reaches the account page', async ({ page, hostedApp: app }) => {
    const watch = watchResponses(page, app);
    const email = newEmail();

    await signUp(page, app, email);
    await page.goto(`${app.origin}/account`);
    await expect(page).toHaveURL(`${app.origin}/verify-email`);
    await page.getByRole('button', { name: 'Send a new link' }).click();
    await expect(page.getByText('We sent a new link.')).toBeVisible();
    await page.goto(await mailedLink(app, 'verify-email'));

    await expect(page).toHaveURL(`${app.origin}/account`);
    await expect(page.getByText(email)).toBeVisible();
    await expect(page.getByRole('navigation').getByRole('link', { name: 'account', exact: true })).toBeVisible();
    expectNowhere(watch, { password: PASSWORD });
});

policyTest(
    'a forgotten password is reset through the mailed link, whose token stays out of every page',
    async ({ page, hostedApp: app }) => {
        const email = await verifiedAccount(page, app);
        await page.getByRole('button', { name: 'Log out' }).click();
        await expect(page).toHaveURL(`${app.origin}/log-in`);
        const watch = watchResponses(page, app);

        await page.getByRole('link', { name: 'Forgot your password?' }).click();
        await expect(page.getByRole('heading', { name: 'Reset your password' })).toBeVisible();
        await page.getByLabel('Email').fill(email);
        await page.getByRole('button', { name: 'Send the link' }).click();
        await expect(page.getByText('If an account has that email')).toBeVisible();
        const link = await mailedLink(app, 'reset-password');
        const token = new URL(link).pathname.split('/').at(-1) ?? '';
        await page.goto(link);

        await expect(page).toHaveURL(`${app.origin}/reset-password`);
        const password = 'a new password for the browser';
        await page.getByLabel('New password', { exact: true }).fill(password);
        await page.getByLabel('The new password again').fill(password);
        await page.getByRole('button', { name: 'Set the password' }).click();
        await expect(page.getByText('Your password is reset.')).toBeVisible();
        await logIn(page, app, email, password);
        await expect(page).toHaveURL(`${app.origin}/account`);

        expectNowhere(watch, { 'the reset token': token, 'the new password': password });
        const after = watch.addresses.filter((address) => !address.startsWith(link));
        expect(after.filter((address) => address.includes(token))).toEqual([]);
    },
);

policyTest(
    'a person signs up through GitHub, and the code stays out of every page',
    async ({ page, hostedApp: app, github }) => {
        const email = newEmail();
        github.signInAs({ id: randomInt(1_000_000), login: 'ada', email, verified: true });
        const watch = watchResponses(page, app);

        await page.goto(`${app.origin}/log-in`);
        await page.getByRole('link', { name: 'Log in with GitHub' }).click();

        await expect(page).toHaveURL(`${app.origin}/account`);
        await expect(page.getByText(email)).toBeVisible();
        await expect(page.getByRole('row', { name: /GitHub/u })).toContainText('Linked');
        const code = github.codes.at(-1) ?? '';
        expectNowhere(watch, { 'the provider code': code });
        expect(page.url()).not.toContain(code);
    },
);

policyTest('an email GitHub did not verify signs up nobody', async ({ page, hostedApp: app, github }) => {
    github.signInAs({ id: randomInt(1_000_000), login: 'grace', email: newEmail(), verified: false });

    await page.goto(`${app.origin}/log-in`);
    await page.getByRole('link', { name: 'Log in with GitHub' }).click();

    await expect(page).toHaveURL(`${app.origin}/log-in`);
    await expect(page.getByRole('alert')).toContainText('did not confirm an email address');
});

policyTest(
    'an account links GitHub after it confirms its password, and unlinks it',
    async ({ page, hostedApp: app, github }) => {
        await verifiedAccount(page, app);
        github.signInAs({ id: randomInt(1_000_000), login: 'lin', email: newEmail(), verified: true });

        await page.getByRole('button', { name: 'Link GitHub' }).click();
        await expect(page).toHaveURL(`${app.origin}/confirm-password`);
        await page.getByLabel('Password').fill(PASSWORD);
        await page.getByRole('button', { name: 'Confirm' }).click();
        // The link asked for before the confirmation goes on by itself.
        await expect(page.getByText('GitHub is linked.')).toBeVisible();
        await expect(page).toHaveURL(`${app.origin}/account`);
        await page.getByRole('button', { name: 'Unlink GitHub' }).click();
        await expect(page.getByText('GitHub is unlinked.')).toBeVisible();
    },
);

policyTest('Back after a link that went on by itself does not link again', async ({ page, hostedApp: app, github }) => {
    await verifiedAccount(page, app);
    github.signInAs({ id: randomInt(1_000_000), login: 'back', email: newEmail(), verified: true });
    await page.getByRole('button', { name: 'Link GitHub' }).click();
    await expect(page).toHaveURL(`${app.origin}/confirm-password`);
    await page.getByLabel('Password').fill(PASSWORD);
    await page.getByRole('button', { name: 'Confirm' }).click();
    await expect(page.getByText('GitHub is linked.')).toBeVisible();
    const sent = github.codes.length;

    const links: string[] = [];
    page.on('request', (request) => {
        if (request.method() === 'POST' && request.url().endsWith('/account/providers/github')) {
            links.push(request.url());
        }
    });
    await page.goBack();
    await expect(page).toHaveURL(`${app.origin}/account`);
    await expect(page.getByRole('row', { name: /GitHub/u })).toBeVisible();
    // The page sends a held write right after it renders; give it the time a wrong send needs.
    await page.waitForLoadState('networkidle');
    await page.waitForTimeout(500);
    expect(links, 'the link was sent again').toEqual([]);
    expect(github.codes.length).toBe(sent);
});

policyTest('every account page keeps the page policy', async ({ page, hostedApp: app }) => {
    for (const [path, heading] of [
        ['/', 'oxabl-cache'],
        ['/sign-up', 'Sign up'],
        ['/log-in', 'Log in'],
        ['/forgot-password', 'Reset your password'],
        ['/reset-password', 'Choose a new password'],
    ] as const) {
        await page.goto(`${app.origin}${path}`);
        await expect(page.getByRole('heading', { name: heading, level: 1 })).toBeVisible();
    }
    await verifiedAccount(page, app);
    await page.goto(`${app.origin}/confirm-password`);
    await expect(page.getByRole('heading', { name: 'Confirm it is you', level: 1 })).toBeVisible();
});
