import { randomBytes, randomUUID } from 'node:crypto';
import { expect, policyTest } from './support/fixtures';
import { expectNowhere, watchResponses } from './support/accounts';
import { expectFieldError } from './support/fields';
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
        await page.getByLabel('Identity provider', { exact: true }).selectOption('google');
        await expect(page.getByText(/^Google is not supported yet/u)).toBeVisible();
        await expect(
            page.getByRole('button', { name: 'Continue to the test sign-in' }),
            'no pair for Google',
        ).toHaveCount(0);
        await page.getByLabel('Identity provider', { exact: true }).selectOption('zitadel');
        const zitadel = page.locator('[data-provider=zitadel]');
        await expect(zitadel).toContainText('create one application of type Native');
        await expect(zitadel.locator('pre')).toContainText("api.v1.claims.setClaim('groups', keys);");
        await expect(zitadel.locator('[data-state=zitadel-audience]'), 'no "not usable" notice').toHaveCount(0);
        await page.getByLabel('Identity provider', { exact: true }).selectOption('keycloak');

        // Step 2: a refused issuer, then the pair.
        await page.getByLabel('Issuer', { exact: true }).fill(`${world.idp.issuer.replace('.test', '.test:8443')}`);
        await page.getByLabel('Client id', { exact: true }).fill('a-client');
        await page.getByRole('button', { name: 'Continue to the test sign-in' }).click();
        await expectFieldError(page, 'Issuer', /must have no port/u);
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

policyTest(
    'an owner names a second client for the CLI, whose secret reaches only the cache server, and login proves it',
    async ({ page, hostedApp: app, world }) => {
        const id = await openWizard(page, app);
        const base = `${app.origin}/orgs/${id}`;
        const subject = `owner-${randomBytes(6).toString('hex')}`;
        const browserId = `spa-${randomUUID()}`;
        const nativeId = `native-${randomUUID()}`;
        const secret = `fake-native-client-secret-${randomBytes(8).toString('hex')}`;
        await world.idp.useClients(subject, [
            { id: browserId, code: true, device: false, redirects: [`${base}/sign-in/callback`] },
            { id: nativeId, code: true, device: true, secret, redirects: [] },
        ]);
        const responses = watchResponses(page, app);

        // Auth0: a single-page application for the browser, a native one for the CLI.
        await page.getByLabel('Identity provider', { exact: true }).selectOption('auth0');
        await expect(page.locator('[data-provider=auth0]')).toContainText('Native application');
        await page.getByLabel('Issuer', { exact: true }).fill(world.idp.clientsIssuer);
        await page.getByLabel('Single-Page Application client id', { exact: true }).fill(browserId);
        await page.getByLabel('Native application client id', { exact: true }).fill(nativeId);
        await page.getByRole('button', { name: 'Continue to the test sign-in' }).click();
        await expect(page.locator('[data-state=test]')).toContainText(nativeId);

        await page.getByRole('button', { name: 'Sign in with the identity provider' }).click();
        await expect(page.locator('[data-state=preview]')).toBeVisible();
        await expect(page.getByTestId('identity').getByRole('code').filter({ hasText: subject })).toBeVisible();
        await page.getByLabel(/^Client secret of the CLI client/u).fill(secret);
        await page.getByRole('button', { name: 'Create the tenant' }).click();

        await expect(
            page.getByText('The tenant is created. You are its first administrator and signed in to its caches.'),
        ).toBeVisible();
        const done = page.locator('[data-state=done]');
        await expect(done.locator('[data-flow=device]')).toHaveAttribute('data-flow-state', 'pending');
        await expect(done.locator('[data-state=flows-pending]')).toContainText('within 24 hours');
        await expect(page.getByTestId('login-table')).toHaveText(
            `[login]\nissuer = "${world.idp.clientsIssuer}"\nclient_id = "${browserId}"\n` +
                `device_client_id = "${nativeId}"\nloopback_client_id = "${nativeId}"\n`,
        );

        // The secret reached the server, which gives it to `oxabl-cache login` for the device flow only.
        const tenant = (await done.getByRole('code').first().textContent()) ?? '';
        const config = (await world.loginConfig(tenant)) as {
            clients: Record<string, { client_id: string; state: string; client_secret?: string }>;
        };
        expect(config.clients['browser']?.client_secret, 'no secret for the browser').toBeUndefined();
        expect(config.clients['device']).toEqual({ client_id: nativeId, state: 'pending', client_secret: secret });

        // `oxabl-cache login`: the provider refuses the native client without its secret; with it, the
        // owner's first sign-in proves the pending id.
        expect(await world.idp.deviceSignIn(nativeId, null)).toEqual({ error: 'invalid_client' });
        const signedIn = await world.idp.deviceSignIn(nativeId, secret);
        expect(signedIn.id_token, JSON.stringify(signedIn)).toBeDefined();
        expect(await world.exchange(tenant, signedIn.id_token ?? '')).toBe(200);
        const sentSecret = (await world.idp.clientRequests()).filter((request) => request.secret);
        expect(sentSecret.map((request) => request.endpoint)).toEqual(['token']);
        await page.reload();
        await expect(done.locator('[data-flow=device]')).toHaveAttribute('data-flow-state', 'active');

        expectNowhere(responses, { 'the client secret': secret });
        expect(app.log().includes(secret), 'the client secret in the app log').toBe(false);
        expect(await page.content(), 'the client secret in the page').not.toContain(secret);
    },
);
