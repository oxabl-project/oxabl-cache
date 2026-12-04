import { randomBytes } from 'node:crypto';
import { expect, policyTest } from './support/fixtures';
import { expectNowhere, watchResponses } from './support/accounts';
import { namePair, openWizard, testSignIn } from './support/wizard';

policyTest(
    'an owner sets up the identity provider and ends signed in to the new tenant',
    async ({ page, hostedApp: app, world }) => {
        const id = await openWizard(page, app);
        const base = `${app.origin}/orgs/${id}`;
        const subject = `owner-${randomBytes(6).toString('hex')}`;
        const responses = watchResponses(page, app);
        const policies = new Map<string, string>();
        page.on('response', (response) => {
            const url = new URL(response.url());
            if (url.origin === app.origin && response.request().resourceType() === 'document') {
                policies.set(url.pathname, response.headers()['content-security-policy'] ?? '');
            }
        });

        // Step 1: the registration's values, for this organization.
        await expect(page.getByText(`${base}/sign-in/callback`, { exact: true })).toBeVisible();
        await expect(page.getByText('http://127.0.0.1/*', { exact: true })).toBeVisible();
        await page.getByLabel('Identity provider', { exact: true }).selectOption('unsupported');
        await expect(page.getByText(/^Okta: not supported yet/u)).toBeVisible();
        await page.getByLabel('Identity provider', { exact: true }).selectOption('keycloak');

        // Step 2: a refused issuer, then the pair.
        await page.getByLabel('Issuer', { exact: true }).fill(`${world.idp.issuer.replace('.test', '.test:8443')}`);
        await page.getByLabel('Client id', { exact: true }).fill('a-client');
        await page.getByRole('button', { name: 'Continue to the test sign-in' }).click();
        await expect(page.getByText(/must have no port/u)).toBeVisible();
        const clientId = await namePair(page, world);
        const issuerOrigin = new URL(world.idp.issuer).origin;
        expect(policies.get(`/orgs/${id}/identity-provider`)).toContain(`connect-src 'self' ${issuerOrigin};`);

        // Step 3: the test sign-in, through the organization's callback address.
        await testSignIn(page, world, clientId, subject);
        const authorization = (await world.idp.authorizations()).filter((query) => query.get('client_id') === clientId);
        expect(authorization).toHaveLength(1);
        expect(authorization[0]?.get('prompt')).toBe('login');
        expect(authorization[0]?.get('code_challenge_method')).toBe('S256');
        expect(authorization[0]?.get('redirect_uri')).toBe(`${base}/sign-in/callback`);
        expect(policies.get(`/orgs/${id}/sign-in/callback`)).toContain(
            `connect-src 'self' ${issuerOrigin} ${world.idp.tokenOrigin};`,
        );

        // Step 4: the preview names the person and the claims a policy can use.
        await expect(page.getByTestId('identity').getByRole('code').filter({ hasText: subject })).toBeVisible();
        await expect(page.getByTestId('policy-claims').getByText('/oxabl-readers, /oxabl-admins')).toBeVisible();

        // Step 5: the tenant, and a cache session in it.
        await page.getByRole('button', { name: 'Create the tenant' }).click();
        await expect(
            page.getByText('The tenant is created. You are its first administrator and signed in to its caches.'),
        ).toBeVisible();
        await expect(page.locator('[data-state=done]').getByText(clientId)).toBeVisible();
        await expect(page.getByText(`client_id = "${clientId}"`)).toBeVisible();
        await page.getByRole('link', { name: 'caches', exact: true }).first().click();
        await expect(page).toHaveURL(`${base}/caches`);
        await expect(page.getByRole('heading', { name: 'Caches', level: 1 })).toBeVisible();
        await expect(page.getByText('This account sees no cache yet.')).toBeVisible();

        // An operator token is `oxo_<id>_<secret>`; the secret may hold `_` itself.
        const secret = /^oxo_[^_]+_(.+)$/u.exec(world.appOperatorToken)?.[1] ?? '';
        expectNowhere(responses, { 'the operator token': world.appOperatorToken, 'its secret': secret });
    },
);
