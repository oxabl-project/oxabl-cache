import { spawnSync } from 'node:child_process';
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test as base, type Browser, type BrowserContext, type Page } from '@playwright/test';
import { BINARY, environment, newPerson, run, start, type Person } from './support/cli';
import {
    claimsOf,
    deviceGrant,
    approveDevice,
    keycloakLogin,
    keycloakReauthenticate,
    loopbackIdToken,
} from './support/flows';
import { confirmPassword, openWizard } from '../browser/support/wizard';
import { CLIENT_ID, ISSUER, ORIGIN, USER, type ClientSettings } from './support/keycloak';
import { startStack, type Stack } from './support/stack';

/** What each step found, one line each, for the report. */
const RESULTS = process.env['IDP_SPIKE_RESULTS'] ?? path.join(import.meta.dirname, '../../test-results/idp-spike.log');

function record(step: string, outcome: string): void {
    appendFileSync(RESULTS, `${step}: ${outcome}\n`);
}

const POLICY_MESSAGE = /content security policy|trusted ?type|trustedscript|refused to|violat/i;

/** Every sign that the page broke its own policy: the browser suite's rule, for this page. */
function watchPolicy(page: Page): string[] {
    const found: string[] = [];
    page.on('console', (message) => {
        if (POLICY_MESSAGE.test(message.text())) {
            found.push(`console ${message.type()}: ${message.text()}`);
        }
    });
    page.on('pageerror', (error) => found.push(`page error: ${error.message}`));
    page.on('requestfailed', (request) => {
        if (/BLOCKED_BY_CSP/.test(request.failure()?.errorText ?? '')) {
            found.push(`request blocked by CSP: ${request.url()}`);
        }
    });
    void page.addInitScript(() => {
        document.addEventListener('securitypolicyviolation', (event) => {
            console.error(
                `securitypolicyviolation: ${event.effectiveDirective} blocked ${event.blockedURI || 'inline'}`,
            );
        });
    });
    return found;
}

const test = base.extend<object, { stack: Stack }>({
    stack: [
        async ({ browser }, use) => {
            mkdirSync(path.dirname(RESULTS), { recursive: true });
            writeFileSync(RESULTS, '');
            const stack = await startStack();
            try {
                await stack.keycloak.configure(stack.clientSettings());
                const { idToken } = await loopbackIdToken(stack.keycloak.ca, browser);
                await stack.asAdmin('POST', '/v1/tenant/oidc/issuers', {
                    issuer: ISSUER,
                    shape: 'custom',
                    id_claims: ['sub'],
                });
                await stack.setSignIn(idToken);
                await use(stack);
            } finally {
                await stack.stop();
            }
        },
        { scope: 'worker', timeout: 180_000 },
    ],
});

test.describe.configure({ mode: 'serial' });

const readerPolicy = (name: string, claim: string, value: string, caches: string[]) => ({
    name,
    issuer: ISSUER,
    claim,
    value,
    grants: caches.map((cache) => ({ cache, scopes: ['read'] })),
});

test('1 the ID token carries no group or role claim until a mapper is added', async ({ stack, browser }) => {
    const { idToken, redirectUri } = await loopbackIdToken(stack.keycloak.ca, browser);
    const claims = claimsOf(idToken);
    record('default ID token claims', Object.keys(claims).sort().join(' '));
    record('loopback redirect', `${redirectUri} was accepted by the registration "http://127.0.0.1/*"`);
    expect(claims['aud'], 'the audience is the client id').toBe(CLIENT_ID);
    expect(claims['iss']).toBe(ISSUER);
    expect(typeof claims['jti'], 'the ID token has a jti, as a sign-in change needs').toBe('string');
    for (const name of ['groups', 'roles', 'realm_access', 'resource_access']) {
        expect(claims, `no ${name} claim by default`).not.toHaveProperty(name);
    }

    await stack.keycloak.addClaimMappers();
    const mapped = claimsOf((await loopbackIdToken(stack.keycloak.ca, browser)).idToken);
    record(
        'mapped ID token claims',
        `groups=${JSON.stringify(mapped['groups'])} roles=${JSON.stringify(mapped['roles'])}`,
    );
    expect(mapped['groups']).toEqual(['/oxabl-readers']);
    expect(mapped['roles'], 'the realm roles mapper also lists the default roles').toContain('reader');
});

test('2 access policies match the groups claim and the roles claim', async ({ stack }) => {
    const [docs, monorepo] = [stack.caches['Docs site'], stack.caches['Monorepo main']];
    await stack.asAdmin(
        'POST',
        '/v1/tenant/access-policies',
        readerPolicy('readers', 'groups', '/oxabl-readers', [docs]),
    );
    await stack.asAdmin('POST', '/v1/tenant/access-policies', readerPolicy('roles', 'roles', 'reader', [monorepo]));
    record('access policy', 'groups=/oxabl-readers and roles=reader were accepted');
});

test('3 the app signs a member in through the browser, under the page lock-down', async ({ stack, browser }) => {
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    const page = await context.newPage();
    const violations = watchPolicy(page);
    const authorizations: URL[] = [];
    const tokenCalls: { status: number; cors: string | undefined }[] = [];
    page.on('request', (request) => {
        if (request.url().startsWith(`${ORIGIN}/realms/`) && request.url().includes('/auth?')) {
            authorizations.push(new URL(request.url()));
        }
    });
    page.on('response', (response) => {
        if (response.url().endsWith('/protocol/openid-connect/token')) {
            tokenCalls.push({ status: response.status(), cors: response.headers()['access-control-allow-origin'] });
        }
    });

    await page.goto(`${stack.app.origin}/sign-in?tenant=${stack.tenant}`);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await keycloakLogin(page);
    await expect(page).toHaveURL(`${stack.app.origin}/caches`);
    await expect(page.getByRole('rowheader', { name: 'Monorepo main' })).toBeVisible();
    await expect(page.getByRole('rowheader', { name: 'Docs site' })).toBeVisible();

    const asked = authorizations.at(-1);
    expect(asked?.searchParams.get('code_challenge_method')).toBe('S256');
    expect(asked?.searchParams.get('client_id')).toBe(CLIENT_ID);
    expect(asked?.searchParams.get('redirect_uri')).toBe(`${stack.app.origin}/sign-in/callback`);
    expect(tokenCalls.map((call) => call.status)).toEqual([200]);
    record(
        'browser sign-in',
        `caches page reached; the token endpoint answered ${String(tokenCalls[0]?.status)} with access-control-allow-origin ${String(tokenCalls[0]?.cors)}`,
    );
    expect(violations, 'CSP and Trusted Types violations').toEqual([]);
    await context.close();
});

test('4 the browser sign-in fails without the web origin', async ({ stack, browser }) => {
    const without: ClientSettings = stack.clientSettings({ webOrigins: [] });
    await stack.keycloak.updateClient(without);
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    const page = await context.newPage();
    const failed: string[] = [];
    page.on('requestfailed', (request) =>
        failed.push(`${request.method()} ${request.url()} ${request.failure()?.errorText ?? ''}`),
    );
    await page.goto(`${stack.app.origin}/sign-in?tenant=${stack.tenant}`);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await keycloakLogin(page);
    await expect(page).toHaveURL(new RegExp(`^${stack.app.origin}/sign-in/callback`));
    await expect.poll(() => failed.length, 'the token request fails in the browser').toBeGreaterThan(0);
    expect(failed.join('\n')).toContain('/protocol/openid-connect/token');
    await expect(page.getByRole('rowheader', { name: 'Monorepo main' })).toHaveCount(0);
    record(
        'break: no web origin',
        `the sign-in fails; failed requests: ${failed.join(' | ')}; page: ${(await page.locator('main').innerText()).replace(/\s+/g, ' ').slice(0, 200)}`,
    );
    await context.close();
    await stack.keycloak.updateClient(stack.clientSettings());
});

/** A tenant the harness acts in as its administrator. */
interface Tenant {
    readonly id: string;
    readonly clientId: string;
    /** The directory name of the owner's machine. */
    readonly owner: string;
    /** A call to the cache server as a tenant administrator. */
    readonly asAdmin: (method: string, route: string, body?: unknown) => Promise<unknown>;
}

const mainTenant = (stack: Stack): Tenant => ({
    id: stack.tenant,
    clientId: CLIENT_ID,
    owner: 'owner',
    asAdmin: stack.asAdmin,
});

/** An owner's repository: the owner's identity, a cache the owner's key signs, and `[login]`. */
async function ownerRepository(
    stack: Stack,
    withClientId: boolean,
    tenant: Tenant = mainTenant(stack),
    login?: string,
): Promise<{ owner: Person; cache: string; toml: string }> {
    const owner = newPerson(stack.dir, tenant.owner, stack.caFile);
    const made = JSON.parse(
        run(owner, ['identity', 'new', '--file', path.join(owner.dir, 'identity')], ['--json']),
    ) as { signing_key_hex: string };
    const cache = (
        (await tenant.asAdmin('POST', '/v1/tenant/caches', {
            display_name: 'CLI codebase',
            owner_keys: [made.signing_key_hex],
        })) as {
            id: string;
        }
    ).id;
    await tenant.asAdmin(
        'POST',
        '/v1/tenant/access-policies',
        readerPolicy('cli-readers', 'groups', '/oxabl-readers', [cache]),
    );
    const token = (
        (await tenant.asAdmin('POST', '/v1/tenant/tokens', {
            name: 'owner',
            scopes: ['read', 'cache:admin'],
            caches: [cache],
        })) as {
            token: string;
        }
    ).token;
    const tokenFile = path.join(owner.dir, 'token');
    writeFileSync(tokenFile, `${token}\n`, { mode: 0o600 });
    const init = JSON.parse(
        run(
            owner,
            ['init', '--server', stack.serverUrl, '--tenant', tenant.id, '--cache', cache, '--label', 'owner'],
            ['--json', '--token-file', tokenFile],
        ),
    ) as { cache_toml: string };
    const table =
        login ?? `\n[login]\nissuer = "${ISSUER}"\n${withClientId ? `client_id = "${tenant.clientId}"\n` : ''}`;
    const toml = `${init.cache_toml}${table}`;
    owner.writeCacheToml(toml);
    writeFileSync(path.join(owner.dir, 'token-path'), tokenFile);
    return { owner, cache, toml };
}

let cli: { owner: Person; cache: string; toml: string } | undefined;

test('5 oxabl-cache join: loopback redirect, PKCE required, the ID token filed, an owner approves it', async ({
    stack,
    browser,
}) => {
    cli = await ownerRepository(stack, false);
    const reader = newPerson(stack.dir, 'reader', stack.caFile);
    reader.writeCacheToml(cli.toml);

    const joining = start(reader, ['join']);
    const [, signInUrl] = await joining.stderrMatch(/Sign in at: (\S+)/);
    expect(signInUrl).toContain('code_challenge_method=S256');
    expect(signInUrl).toContain('redirect_uri=http%3A%2F%2F127.0.0.1%3A');
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    const page = await context.newPage();
    await page.goto(signInUrl ?? '');
    await keycloakLogin(page);
    await expect(page.getByText('Signed in. You can close this tab.')).toBeVisible();
    const joined = await joining.done;
    expect(joined.code, joined.stderr).toBe(0);
    record('join', `exit 0, ${joined.stdout.trim().slice(0, 120)}`);

    const tokenFile = readFileSync(path.join(cli.owner.dir, 'token-path'), 'utf8');
    const unpinned = spawnSync(
        BINARY,
        ['approve', '--admit', 'groups=/oxabl-readers', '--json', '--token-file', tokenFile, ...cli.owner.flags],
        { env: environment(cli.owner), encoding: 'utf8' },
    );
    expect(unpinned.status, 'approve refuses a client id the cache.toml does not pin').toBe(1);
    record('approve without client_id in [login]', `${unpinned.stdout.trim()}${unpinned.stderr.trim()}`);
    cli.owner.writeCacheToml(`${cli.toml}client_id = "${CLIENT_ID}"\n`);
    const approval = JSON.parse(
        run(cli.owner, ['approve', '--admit', 'groups=/oxabl-readers'], ['--json', '--token-file', tokenFile]),
    ) as { requests: { decision: string }[] };
    expect(approval.requests[0]?.decision, JSON.stringify(approval)).toBe('approved');
    record('approve', 'the join request was approved by the claim rule groups=/oxabl-readers');
    const status = JSON.parse(run(reader, ['status'])) as { principal: { role: string; label: string } };
    record('status after approval', JSON.stringify(status.principal));
    expect(status.principal.role).toBe('reader');
    await context.close();
});

async function loginAndReadCaches(stack: Stack, browser: Browser, name: string): Promise<BrowserContext> {
    const person = newPerson(stack.dir, name, stack.caFile);
    person.writeCacheToml(cli?.toml ?? '');
    const login = start(person, ['login']);
    const [, complete] = await login.stderrMatch(/or open (\S+)/);
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    const page = await context.newPage();
    await approveDevice(page, complete ?? '');
    const ended = await login.done;
    expect(ended.code, ended.stderr).toBe(0);
    record('login by device grant', `exit 0, ${ended.stdout.trim()}`);
    // The stored session is the member's own: the server answers `/v1/me` for it, by the groups policy.
    const session = JSON.parse(readFileSync(path.join(person.dir, 'state', 'session', stack.tenant), 'utf8')) as {
        token: string;
    };
    const me = await fetch(`${stack.serverUrl}/v1/me`, { headers: { authorization: `Bearer ${session.token}` } });
    const facts = (await me.json()) as { principal?: { label?: string } } & Record<string, unknown>;
    record('session after device login', `/v1/me ${String(me.status)} ${JSON.stringify(facts).slice(0, 200)}`);
    expect(me.status).toBe(200);
    const caches = await fetch(`${stack.serverUrl}/v1/caches/${stack.caches['Docs site']}`, {
        headers: { authorization: `Bearer ${session.token}` },
    });
    expect(caches.status, 'the groups policy grants read on the Docs site cache').toBe(200);
    const loggedOut = JSON.parse(run(person, ['logout'])) as { removed: boolean; revoked: boolean };
    expect(loggedOut).toEqual({ removed: true, revoked: true });
    return context;
}

test('6 oxabl-cache login by device grant works while the client requires PKCE', async ({ stack, browser }) => {
    await stack.keycloak.updateClient(stack.clientSettings({ pkce: 'S256' }));
    const context = await loginAndReadCaches(stack, browser, 'device-pkce');
    await context.close();
});

test('7 oxabl-cache login by device grant works when PKCE is not required, and the browser still works', async ({
    stack,
    browser,
}) => {
    await stack.keycloak.updateClient(stack.clientSettings({ pkce: 'off' }));
    const context = await loginAndReadCaches(stack, browser, 'device');

    const app = await context.newPage();
    await app.goto(`${stack.app.origin}/sign-in?tenant=${stack.tenant}`);
    await app.getByRole('button', { name: 'Sign in' }).click();
    await expect(app.getByRole('rowheader', { name: 'Monorepo main' })).toBeVisible();
    record('browser sign-in with PKCE not required', 'works, the app still sends S256');
    await context.close();
});

test('8 a claim nested in an object matches no policy', async ({ stack, browser }) => {
    await stack.keycloak.addNestedRolesMapper();
    const nested = (await stack.asAdmin('POST', '/v1/tenant/caches', {
        display_name: 'Nested',
        owner_keys: ['07'.repeat(32)],
    })) as {
        id: string;
    };
    await stack.asAdmin(
        'POST',
        '/v1/tenant/access-policies',
        readerPolicy('nested', 'realm_access.roles', 'reader', [nested.id]),
    );
    const { idToken } = await loopbackIdToken(stack.keycloak.ca, browser);
    const claims = claimsOf(idToken);
    expect(claims['realm_access'], 'the ID token nests the roles under realm_access').toHaveProperty('roles');
    const opened = (await (
        await fetch(`${stack.serverUrl}/v1/auth/oidc`, {
            method: 'POST',
            headers: { 'content-type': 'application/json' },
            body: JSON.stringify({ tenant: stack.tenant, id_token: idToken }),
        })
    ).json()) as { token: string };
    const read = (cache: string) =>
        fetch(`${stack.serverUrl}/v1/caches/${cache}`, { headers: { authorization: `Bearer ${opened.token}` } });
    expect((await read(stack.caches['Docs site'])).status, 'the groups policy grants this cache').toBe(200);
    const nestedStatus = (await read(nested.id)).status;
    record(
        'policy on realm_access.roles',
        `the ID token carries ${JSON.stringify(claims['realm_access'])}; the session's read of the cache that policy names answered ${String(nestedStatus)}`,
    );
    expect(nestedStatus, 'a policy cannot name a claim inside an object').toBeGreaterThanOrEqual(403);
});

test('9 a device grant with a PKCE challenge works while the client requires PKCE', async ({ stack, browser }) => {
    await stack.keycloak.updateClient(stack.clientSettings({ pkce: 'S256' }));
    const without = await deviceGrant(stack.keycloak.ca, browser, false);
    expect(without.authorizationStatus, 'no challenge: refused').toBe(400);
    const sent = await deviceGrant(stack.keycloak.ca, browser, true);
    expect(sent.authorizationStatus).toBe(200);
    const idToken = String(sent.token?.['id_token']);
    const claims = claimsOf(idToken);
    record('device grant without PKCE, PKCE required', JSON.stringify(without.authorization));
    record(
        'device grant with PKCE, PKCE required',
        `works; ID token claims: ${Object.keys(claims).sort().join(' ')}; groups=${JSON.stringify(claims['groups'])}`,
    );
    expect(claims['aud']).toBe(CLIENT_ID);
    expect(claims['groups']).toEqual(['/oxabl-readers']);
});

const WIZARD_CLIENT_ID = 'oxabl-wizard-spike';

test('10 the wizard creates a tenant from a registration at Keycloak, and login and join work against it', async ({
    stack,
    browser,
}) => {
    const hosted = await stack.startHostedApp();
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    const page = await context.newPage();
    const violations = watchPolicy(page);
    const authorizations: URL[] = [];
    page.on('request', (request) => {
        if (request.url().startsWith(`${ORIGIN}/realms/`) && request.url().includes('/auth?')) {
            authorizations.push(new URL(request.url()));
        }
    });

    // The owner has a recent confirmation and a single sign-on session at Keycloak already, so only
    // prompt=login makes the test sign-in ask for the password again.
    await context.newPage().then(async (other) => {
        await other.goto(`${ORIGIN}/realms/oxabl/account`);
        await keycloakLogin(other);
        await expect(other).toHaveURL(new RegExp(`^${ORIGIN}/realms/oxabl/account`));
        await other.close();
    });
    const id = await openWizard(page, hosted);
    const base = `${hosted.origin}/orgs/${id}`;
    await confirmPassword(page, hosted);
    await page.goto(`${base}/identity-provider`);
    await page.getByLabel('Identity provider', { exact: true }).selectOption('keycloak');

    // Register the client from the page's own values.
    const shown = await page.locator('[data-provider=keycloak] code').allInnerTexts();
    const redirectUris = shown.filter((text) => text.endsWith('/sign-in/callback') || text.endsWith('/*'));
    const webOrigins = shown.filter((text) => text === hosted.origin);
    expect(redirectUris, 'the page shows the redirect address and the loopback address').toEqual([
        `${base}/sign-in/callback`,
        'http://127.0.0.1/*',
    ]);
    expect(webOrigins, 'the page shows the web origin').toEqual([hosted.origin]);
    await stack.keycloak.addClient(WIZARD_CLIENT_ID, {
        redirectUris,
        webOrigins,
        pkce: 'S256',
        deviceGrant: true,
        publicClient: true,
    });
    // The page tells the owner to add the group claim for access policies.
    await stack.keycloak.addClaimMappers(WIZARD_CLIENT_ID);
    await page.getByLabel('Issuer', { exact: true }).fill(ISSUER);
    await page.getByLabel('Client id', { exact: true }).fill(WIZARD_CLIENT_ID);
    await page.getByRole('button', { name: 'Continue to the test sign-in' }).click();
    await expect(page.locator('[data-state=test]')).toBeVisible();

    // The test sign-in asks for the password again, though a session exists.
    await page.getByRole('button', { name: 'Sign in with the identity provider' }).click();
    await keycloakReauthenticate(page);
    await expect(page.locator('[data-state=preview]')).toBeVisible();
    const asked = authorizations.filter((url) => url.searchParams.get('client_id') === WIZARD_CLIENT_ID).at(-1);
    expect(asked?.searchParams.get('prompt')).toBe('login');
    expect(asked?.searchParams.get('code_challenge_method')).toBe('S256');
    expect(asked?.searchParams.get('redirect_uri')).toBe(`${base}/sign-in/callback`);
    await expect(page.getByTestId('identity').getByText(USER.email, { exact: true })).toBeVisible();

    await page.getByRole('button', { name: 'Create the tenant' }).click();
    await expect(
        page.getByText('The tenant is created. You are its first administrator and signed in to its caches.'),
    ).toBeVisible();
    const tenant = (await page.locator('[data-state=done] p code').first().innerText()).trim();
    const loginTable = await page.locator('pre code').filter({ hasText: '[login]' }).innerText();
    expect(loginTable).toContain(`issuer = "${ISSUER}"`);
    expect(loginTable).toContain(`client_id = "${WIZARD_CLIENT_ID}"`);
    await page.getByRole('link', { name: 'caches', exact: true }).first().click();
    await expect(page).toHaveURL(`${base}/caches`);
    await expect(page.getByRole('heading', { name: 'Caches', level: 1 })).toBeVisible();
    await expect(page.getByText('This account sees no cache yet.')).toBeVisible();
    record('wizard against Keycloak', `tenant ${tenant} created for ${id}; the owner's cache session reads /caches`);

    // The owner is the tenant's administrator at Keycloak's own ID token.
    const { idToken } = await loopbackIdToken(stack.keycloak.ca, browser, { clientId: WIZARD_CLIENT_ID });
    const opened = await fetch(`${stack.serverUrl}/v1/auth/oidc`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ tenant, id_token: idToken }),
    });
    expect(opened.status, 'the wizard client signs in to the new tenant').toBe(200);
    const session = ((await opened.json()) as { token: string }).token;
    const asOwner = async (method: string, route: string, body?: unknown): Promise<unknown> => {
        const answer = await fetch(`${stack.serverUrl}${route}`, {
            method,
            headers: { authorization: `Bearer ${session}`, 'content-type': 'application/json' },
            body: body === undefined ? null : JSON.stringify(body),
        });
        const text = await answer.text();
        expect(answer.ok, `${method} ${route}: ${String(answer.status)} ${text}`).toBe(true);
        return text === '' ? null : (JSON.parse(text) as unknown);
    };
    const target: Tenant = { id: tenant, clientId: WIZARD_CLIENT_ID, owner: 'wizard-owner', asAdmin: asOwner };
    const repository = await ownerRepository(stack, true, target, `\n${loginTable}`);

    // `join`: the loopback redirect and PKCE, against the new tenant.
    const joiner = newPerson(stack.dir, 'wizard-joiner', stack.caFile);
    joiner.writeCacheToml(repository.toml);
    const joining = start(joiner, ['join']);
    const [, signInUrl] = await joining.stderrMatch(/Sign in at: (\S+)/);
    expect(signInUrl).toContain(`client_id=${WIZARD_CLIENT_ID}`);
    const joinContext = await browser.newContext({ ignoreHTTPSErrors: true });
    const joinPage = await joinContext.newPage();
    await joinPage.goto(signInUrl ?? '');
    await keycloakLogin(joinPage);
    await expect(joinPage.getByText('Signed in. You can close this tab.')).toBeVisible();
    const joined = await joining.done;
    expect(joined.code, joined.stderr).toBe(0);
    record('wizard tenant: join', `exit 0, ${joined.stdout.trim().slice(0, 120)}`);
    await joinContext.close();

    // `login`: the device grant, and a session in the new tenant.
    const member = newPerson(stack.dir, 'wizard-member', stack.caFile);
    member.writeCacheToml(repository.toml);
    const login = start(member, ['login']);
    const [, complete] = await login.stderrMatch(/or open (\S+)/);
    const loginContext = await browser.newContext({ ignoreHTTPSErrors: true });
    await approveDevice(await loginContext.newPage(), complete ?? '');
    const ended = await login.done;
    expect(ended.code, ended.stderr).toBe(0);
    const stored = JSON.parse(readFileSync(path.join(member.dir, 'state', 'session', tenant), 'utf8')) as {
        token: string;
    };
    const me = await fetch(`${stack.serverUrl}/v1/me`, { headers: { authorization: `Bearer ${stored.token}` } });
    expect(me.status, "the device-grant session is the new tenant's").toBe(200);
    record('wizard tenant: login', `exit 0, /v1/me ${String(me.status)}`);
    await loginContext.close();

    expect(violations, 'CSP and Trusted Types violations').toEqual([]);
    await context.close();
});

test.describe('each setting of the registration is needed', () => {
    test.afterEach(async ({ stack }) => {
        await stack.keycloak.updateClient(stack.clientSettings());
    });

    test('A no redirect address: the browser sign-in stops at Keycloak', async ({ stack, browser }) => {
        await stack.keycloak.updateClient(stack.clientSettings({ redirectUris: [] }));
        const context = await browser.newContext({ ignoreHTTPSErrors: true });
        const page = await context.newPage();
        await page.goto(`${stack.app.origin}/sign-in?tenant=${stack.tenant}`);
        await page.getByRole('button', { name: 'Sign in' }).click();
        await expect(page.getByText('Invalid parameter: redirect_uri')).toBeVisible();
        record('break: no redirect address', 'Keycloak shows "Invalid parameter: redirect_uri"');
        await context.close();
    });

    test('B no loopback address: join stops at Keycloak', async ({ stack, browser }) => {
        await stack.keycloak.updateClient(
            stack.clientSettings({ redirectUris: [`${stack.app.origin}/sign-in/callback`] }),
        );
        const person = newPerson(stack.dir, 'no-loopback', stack.caFile);
        person.writeCacheToml(cli?.toml ?? '');
        const joining = start(person, ['join']);
        const [, signInUrl] = await joining.stderrMatch(/Sign in at: (\S+)/);
        const context = await browser.newContext({ ignoreHTTPSErrors: true });
        const page = await context.newPage();
        await page.goto(signInUrl ?? '');
        await expect(page.getByText('Invalid parameter: redirect_uri')).toBeVisible();
        record(
            'break: no loopback address',
            'Keycloak shows "Invalid parameter: redirect_uri"; the CLI keeps waiting for a callback that never comes',
        );
        joining.kill();
        await context.close();
    });

    test('C no device grant: login is refused', async ({ stack }) => {
        await stack.keycloak.updateClient(stack.clientSettings({ deviceGrant: false }));
        const person = newPerson(stack.dir, 'no-device', stack.caFile);
        person.writeCacheToml(cli?.toml ?? '');
        const ended = await start(person, ['login']).done;
        record('break: no device grant', `exit ${String(ended.code)}: ${ended.stderr.trim()}`);
        expect(ended.code).not.toBe(0);
    });

    test('D a confidential client: the token request fails without a secret', async ({ stack, browser }) => {
        await stack.keycloak.updateClient(stack.clientSettings({ publicClient: false }));
        const context = await browser.newContext({ ignoreHTTPSErrors: true });
        const page = await context.newPage();
        const statuses: number[] = [];
        page.on('response', (response) => {
            if (response.url().endsWith('/protocol/openid-connect/token')) {
                statuses.push(response.status());
            }
        });
        await page.goto(`${stack.app.origin}/sign-in?tenant=${stack.tenant}`);
        await page.getByRole('button', { name: 'Sign in' }).click();
        await keycloakLogin(page);
        await expect.poll(() => statuses.length).toBeGreaterThan(0);
        record('break: client authentication on', `the token endpoint answered ${statuses.join(', ')}`);
        expect(statuses[0]).toBe(401);
        await context.close();
    });
});
