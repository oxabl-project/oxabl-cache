import { spawnSync } from 'node:child_process';
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test as base, type Browser, type BrowserContext } from '@playwright/test';
import { BINARY, environment, newPerson, run, start, type Person } from './support/cli';
import { claimsOf } from './support/flows';
import {
    ownerRepository as sharedOwnerRepository,
    readerPolicy as sharedReaderPolicy,
    watchPolicy,
    type Tenant,
} from './support/shared';
import { startStack, type Stack } from './support/stack';
import { confirmPassword, openWizard } from '../browser/support/wizard';
import {
    ISSUER,
    ORIGIN,
    USER,
    READER_ROLE,
    authorize,
    discovery,
    getFrom,
    postForm,
    zitadelSetup,
    type ApplicationSettings,
    type Zitadel,
} from './support/zitadel';
import { approveDevice, deviceGrant, loopbackIdToken, zitadelLogin } from './support/zitadel-flows';

/**
 * Whether the cache server under test accepts an ID token whose `aud` holds several entries, one
 * of them the client id. Zitadel puts the client id of every application of the project and the
 * project's id in `aud`, so a server that accepts one audience only refuses every Zitadel token
 * (test 4). The tests of the flows through the server run only when this is set.
 */
const SERVER_ACCEPTS_AUDIENCE_ARRAY = process.env['IDP_SPIKE_AUDIENCE_ARRAY'] === '1';

/** What each step found, one line each, for the report. */
const RESULTS =
    process.env['IDP_SPIKE_ZITADEL_RESULTS'] ??
    path.join(import.meta.dirname, '../../test-results/idp-spike-zitadel.log');

function record(step: string, outcome: string): void {
    appendFileSync(RESULTS, `${step}: ${outcome}\n`);
}

type ZitadelStack = Stack<Zitadel>;

const APP_REDIRECT = (stack: ZitadelStack) => `${stack.appOrigin}/sign-in/callback`;
const LOOPBACK = 'http://127.0.0.1/callback';

/** The registration of the one Native application, as the wizard's text describes it. */
const settings = (stack: ZitadelStack, overrides: Partial<ApplicationSettings> = {}): ApplicationSettings => ({
    kind: 'native',
    redirectUris: [APP_REDIRECT(stack), LOOPBACK],
    additionalOrigins: [stack.appOrigin],
    deviceGrant: true,
    devMode: false,
    rolesInIdToken: false,
    ...overrides,
});

const test = base.extend<object, { stack: ZitadelStack }>({
    stack: [
        async ({ browser }, use) => {
            mkdirSync(path.dirname(RESULTS), { recursive: true });
            writeFileSync(RESULTS, '');
            const stack = await startStack(zitadelSetup);
            try {
                await stack.idp.configure(settings(stack));
                if (SERVER_ACCEPTS_AUDIENCE_ARRAY) {
                    const { idToken } = await loopbackIdToken(stack.idp.ca, browser, stack.idp.clientId());
                    await stack.asAdmin('POST', '/v1/tenant/oidc/issuers', {
                        issuer: ISSUER,
                        shape: 'custom',
                        id_claims: ['sub'],
                    });
                    await stack.setSignIn(idToken);
                }
                await use(stack);
            } finally {
                await stack.stop();
            }
        },
        { scope: 'worker', timeout: 240_000 },
    ],
});

test.describe.configure({ mode: 'serial' });

const TOKEN = '/oauth/v2/token';

test('1 the ID token holds a groups claim only once an action adds it', async ({ stack, browser }) => {
    const clientId = stack.idp.clientId();
    const first = claimsOf((await loopbackIdToken(stack.idp.ca, browser, clientId)).idToken);
    record('default ID token claims', Object.keys(first).sort().join(' '));
    expect(first['iss']).toBe(ISSUER);
    expect(first['sub'], 'the subject is the user id').toBe(stack.idp.userId());
    expect(
        first,
        'the ID token has no jti, so a sign-in proof is named by the hash of the whole token',
    ).not.toHaveProperty('jti');
    for (const name of ['groups', 'roles', 'urn:zitadel:iam:org:project:roles']) {
        expect(first, `no ${name} claim by default`).not.toHaveProperty(name);
    }

    await stack.idp.addGroupsAction();
    const mapped = claimsOf((await loopbackIdToken(stack.idp.ca, browser, clientId)).idToken);
    record('ID token claims with the action', Object.keys(mapped).sort().join(' '));
    expect(mapped['groups'], 'the action turns the role keys into a top-level array').toEqual([READER_ROLE]);
    expect(mapped, 'the application does not put the roles object in the ID token').not.toHaveProperty(
        'urn:zitadel:iam:org:project:roles',
    );
});

test('2 the roles claim of Zitadel is an object, which a policy cannot match', async ({ stack, browser }) => {
    const application = stack.idp.application();
    await stack.idp.updateApplication(application, settings(stack, { rolesInIdToken: true }));
    const claims = claimsOf((await loopbackIdToken(stack.idp.ca, browser, application.clientId)).idToken);
    await stack.idp.updateApplication(application, settings(stack));
    const roles = claims['urn:zitadel:iam:org:project:roles'];
    record('roles claim', JSON.stringify(roles));
    expect(roles, 'the roles claim maps each role key to the organizations that granted it').toEqual({
        [READER_ROLE]: expect.any(Object),
    });
    expect(Array.isArray(roles)).toBe(false);
    expect(claims['groups'], 'the groups claim from the action is still the array').toEqual([READER_ROLE]);
});

/** The second application of the project: a User Agent application, as a browser app would be registered. */
const userAgentSettings = (stack: ZitadelStack): ApplicationSettings => ({
    kind: 'user-agent',
    redirectUris: [APP_REDIRECT(stack), 'http://127.0.0.1:*/callback'],
    additionalOrigins: [stack.appOrigin],
    deviceGrant: false,
    devMode: true,
    rolesInIdToken: false,
});

test('3 the audience lists every client id of the project and the project id; the subject is the user id', async ({
    stack,
    browser,
}) => {
    const main = stack.idp.clientId();
    const second = await stack.idp.addApplication('oxabl-browser-app', userAgentSettings(stack));
    const forMain = claimsOf((await loopbackIdToken(stack.idp.ca, browser, main)).idToken);
    const forSecond = claimsOf((await loopbackIdToken(stack.idp.ca, browser, second.clientId)).idToken);
    record('aud of a token for the first application', JSON.stringify(forMain['aud']));
    record('aud of a token for the User Agent application', JSON.stringify(forSecond['aud']));
    const audience = [main, second.clientId, stack.idp.projectId()].sort();
    expect([...(forMain['aud'] as string[])].sort(), 'the audience: every client id, then the project id').toEqual(
        audience,
    );
    expect([...(forSecond['aud'] as string[])].sort()).toEqual(audience);
    expect(forMain['azp'], 'azp names the client the token is for').toBe(main);
    expect(forSecond['azp']).toBe(second.clientId);
    expect(forSecond['sub'], 'the subject is the same at two applications of one project').toBe(forMain['sub']);
    expect(forSecond['sub']).toBe(stack.idp.userId());
    record('sub', `${String(forMain['sub'])} at both applications, the id of the user`);
    expect(forMain['iss'], 'the issuer has no trailing slash').toBe(ISSUER);
    expect((await discovery(stack.idp.ca))['issuer'], 'the discovery document names the issuer without a slash').toBe(
        ISSUER,
    );
});

test('4 the cache server refuses a Zitadel ID token as proof of the sign-in', async ({ stack, browser }) => {
    test.skip(SERVER_ACCEPTS_AUDIENCE_ARRAY, 'the server under test accepts an audience array');
    const { idToken } = await loopbackIdToken(stack.idp.ca, browser, stack.idp.clientId());
    await stack.asAdmin('POST', '/v1/tenant/oidc/issuers', { issuer: ISSUER, shape: 'custom', id_claims: ['sub'] });
    const refused = await fetch(`${stack.serverUrl}/v1/tenant/sign-in`, {
        method: 'PUT',
        headers: { authorization: `Bearer ${stack.adminToken}`, 'content-type': 'application/json' },
        body: JSON.stringify({ issuer: ISSUER, client_id: stack.idp.clientId(), id_token: idToken }),
    });
    const body = await refused.text();
    record('sign-in proof with a Zitadel ID token', `${String(refused.status)} ${body}`);
    expect(refused.status).toBe(403);
    expect(body).toContain('the ID token does not prove the issuer and client id');
    const opened = await fetch(`${stack.serverUrl}/v1/auth/oidc`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ tenant: stack.tenant, id_token: idToken }),
    });
    record('member sign-in with a Zitadel ID token', `${String(opened.status)} ${await opened.text()}`);
    expect(opened.status, 'no member session either').toBeGreaterThanOrEqual(400);
});

/** One registration of a loopback redirect address and the addresses a client then tries. */
const LOOPBACK_FORMS: readonly {
    readonly name: string;
    readonly registered: string;
    readonly devMode: boolean;
    readonly tries: Readonly<Record<string, boolean>>;
}[] = [
    {
        name: 'no port, development mode off',
        registered: 'http://127.0.0.1/callback',
        devMode: false,
        tries: {
            'http://127.0.0.1:45123/callback': true,
            'http://127.0.0.1:61000/callback': true,
            'http://127.0.0.1/callback': true,
            'http://127.0.0.1:45123/other': false,
            'http://localhost:45123/callback': true,
            'http://127.0.0.2:45123/callback': true,
            'http://[::1]:45123/callback': true,
            'http://192.0.2.1:45123/callback': false,
            'https://127.0.0.1:45123/callback': true,
        },
    },
    {
        name: 'a port glob, development mode on',
        registered: 'http://127.0.0.1:*/callback',
        devMode: true,
        tries: { 'http://127.0.0.1:45123/callback': true, 'http://127.0.0.1/callback': false },
    },
    {
        name: 'a path glob with no port, development mode on (the Keycloak form)',
        registered: 'http://127.0.0.1/*',
        devMode: true,
        tries: { 'http://127.0.0.1:45123/callback': false, 'http://127.0.0.1/callback': true },
    },
];

test('5 which loopback redirect addresses a Native application accepts', async ({ stack }) => {
    for (const form of LOOPBACK_FORMS) {
        const application = await stack.idp.addApplication(
            `loopback ${form.name}`,
            settings(stack, { redirectUris: [form.registered], devMode: form.devMode }),
        );
        // The application reaches the authorization endpoint a moment after it is created.
        const known = Object.entries(form.tries).find(([, accepted]) => accepted)?.[0] ?? '';
        await expect.poll(async () => (await authorize(stack.idp.ca, application.clientId, known)).status).toBe(302);
        for (const [tried, accepted] of Object.entries(form.tries)) {
            const answer = await authorize(stack.idp.ca, application.clientId, tried);
            record(
                `loopback "${form.registered}" (${form.name}), request "${tried}"`,
                `${String(answer.status)} ${answer.status === 302 ? 'to the login' : answer.body.replace(/\s+/g, ' ').slice(0, 120)}`,
            );
            expect(answer.status === 302, `${form.registered} registered, ${tried} requested`).toBe(accepted);
        }
    }
});

test('6 a Native application takes an https redirect address and the loopback address without Development mode', async ({
    stack,
}) => {
    const hosted = 'https://app.example.test/sign-in/callback';
    const application = await stack.idp.addApplication(
        'https redirect',
        settings(stack, { redirectUris: [hosted, LOOPBACK], devMode: false }),
    );
    await expect.poll(async () => (await authorize(stack.idp.ca, application.clientId, hosted)).status).toBe(302);
    const loopback = await authorize(stack.idp.ca, application.clientId, 'http://127.0.0.1:45123/callback');
    const stranger = await authorize(
        stack.idp.ca,
        application.clientId,
        'https://stranger.example.test/sign-in/callback',
    );
    record(
        'Native application, https redirect and loopback, development mode off',
        `app address 302, loopback ${String(loopback.status)}, another https address ${String(stranger.status)}`,
    );
    expect(loopback.status).toBe(302);
    expect(stranger.status, 'an address that is not registered is refused').toBe(400);
});

test('7 the device grant works with and without a PKCE challenge; the authorization request needs none', async ({
    stack,
    browser,
}) => {
    const clientId = stack.idp.clientId();
    const sent = await deviceGrant(stack.idp.ca, browser, clientId, true);
    expect(sent.authorizationStatus).toBe(200);
    expect(sent.token, JSON.stringify(sent.token)).toHaveProperty('id_token');
    const claims = claimsOf(String(sent.token?.['id_token']));
    expect(claims['groups'], 'the device grant ID token carries the groups claim').toEqual([READER_ROLE]);
    expect(claims['aud']).toContain(clientId);
    const without = await deviceGrant(stack.idp.ca, browser, clientId, false);
    record(
        'device grant',
        `with PKCE: ${String(sent.authorizationStatus)}, token ${Object.keys(sent.token ?? {}).join(' ')}; without PKCE: ${String(without.authorizationStatus)}, token ${Object.keys(without.token ?? {}).join(' ')}`,
    );
    expect(without.authorizationStatus).toBe(200);

    const noChallenge = await authorize(stack.idp.ca, clientId, 'http://127.0.0.1:45123/callback', {
        code_challenge: '',
        code_challenge_method: '',
    });
    record('code grant without a PKCE challenge', `${String(noChallenge.status)} ${noChallenge.body.slice(0, 160)}`);
    expect(noChallenge.status, 'Zitadel does not require PKCE at the authorization endpoint').toBe(302);
});

/** A token request a browser at `origin` makes with a code that is no code: the status and the CORS header of the answer. */
async function tokenRequestFrom(stack: ZitadelStack, origin: string) {
    return postForm(
        stack.idp.ca,
        TOKEN,
        {
            grant_type: 'authorization_code',
            code: 'not-a-code',
            redirect_uri: APP_REDIRECT(stack),
            client_id: stack.idp.clientId(),
            code_verifier: 'x'.repeat(43),
        },
        origin,
    );
}

test('8 the endpoints the app reads from a browser answer every origin', async ({ stack }) => {
    const [token, keys, document] = ['token', 'keys', 'discovery'] as const;
    const origins = [stack.appOrigin, 'https://stranger.example.test'];
    const answers: Record<string, (string | undefined)[]> = { [token]: [], [keys]: [], [document]: [] };
    for (const origin of origins) {
        const posted = await tokenRequestFrom(stack, origin);
        expect(posted.status, 'an invalid code is a 400 from the token endpoint').toBe(400);
        answers[token]?.push(posted.allowOrigin);
        answers[keys]?.push(await getFrom(stack.idp.ca, '/oauth/v2/keys', origin));
        answers[document]?.push(await getFrom(stack.idp.ca, '/.well-known/openid-configuration', origin));
    }
    record(
        'CORS (access-control-allow-origin) for the app origin and for another origin',
        Object.entries(answers)
            .map(([name, [fromApp, fromStranger]]) => `${name}: ${String(fromApp)} | ${String(fromStranger)}`)
            .join('; '),
    );
    for (const [name, [fromApp, fromStranger]] of Object.entries(answers)) {
        expect(fromApp, `${name}: the app origin is allowed`).toBe(stack.appOrigin);
        expect(fromStranger, `${name}: another origin is allowed too`).toBe(origins[1]);
    }
});

test.describe('each setting of the registration is needed', () => {
    test.afterEach(async ({ stack }) => {
        await stack.idp.updateApplication(stack.idp.application(), settings(stack));
        await stack.idp.setRoleAssertion(true);
    });

    test('A no device grant: the device grant is refused', async ({ stack, browser }) => {
        await stack.idp.updateApplication(stack.idp.application(), settings(stack, { deviceGrant: false }));
        const grant = await deviceGrant(stack.idp.ca, browser, stack.idp.clientId(), true);
        record(
            'break: no device grant',
            `device authorization ${String(grant.authorizationStatus)}; token endpoint ${JSON.stringify(grant.token)}`,
        );
        expect(grant.token).toBeDefined();
        expect(grant.token, 'the token endpoint refuses the grant').not.toHaveProperty('id_token');
    });

    test('B no loopback address: the authorization request is refused', async ({ stack }) => {
        await stack.idp.updateApplication(
            stack.idp.application(),
            settings(stack, { redirectUris: [APP_REDIRECT(stack)] }),
        );
        // A change reaches the authorization endpoint a moment after it is made.
        await expect
            .poll(
                async () =>
                    (await authorize(stack.idp.ca, stack.idp.clientId(), 'http://127.0.0.1:45123/callback')).status,
            )
            .toBe(400);
        const refused = await authorize(stack.idp.ca, stack.idp.clientId(), 'http://127.0.0.1:45123/callback');
        record('break: no loopback address', `${String(refused.status)} ${refused.body.slice(0, 200)}`);
    });

    test('C no redirect address for the app: the authorization request is refused', async ({ stack }) => {
        await stack.idp.updateApplication(stack.idp.application(), settings(stack, { redirectUris: [LOOPBACK] }));
        await expect
            .poll(async () => (await authorize(stack.idp.ca, stack.idp.clientId(), APP_REDIRECT(stack))).status)
            .toBe(400);
        const refused = await authorize(stack.idp.ca, stack.idp.clientId(), APP_REDIRECT(stack));
        record('break: no redirect address', `${String(refused.status)} ${refused.body.slice(0, 200)}`);
    });

    test('D another additional origin: the app origin is still answered', async ({ stack }) => {
        await stack.idp.updateApplication(
            stack.idp.application(),
            settings(stack, { additionalOrigins: ['https://other.example.test'] }),
        );
        const answer = await tokenRequestFrom(stack, stack.appOrigin);
        record(
            'break: the app origin is not an additional origin',
            `${String(answer.status)} access-control-allow-origin ${String(answer.allowOrigin)}`,
        );
        expect(answer.allowOrigin, 'the additional origin changes nothing at the token endpoint').toBe(stack.appOrigin);
    });

    test('E the project does not assert roles: the ID token has no groups claim', async ({ stack, browser }) => {
        await stack.idp.addGroupsAction();
        const before = claimsOf((await loopbackIdToken(stack.idp.ca, browser, stack.idp.clientId())).idToken);
        expect(before['groups'], 'with the project asserting roles, the claim is there').toEqual([READER_ROLE]);
        await stack.idp.setRoleAssertion(false);
        const claims = claimsOf((await loopbackIdToken(stack.idp.ca, browser, stack.idp.clientId())).idToken);
        record('break: no role assertion', `ID token claims: ${Object.keys(claims).sort().join(' ')}`);
        expect(claims).not.toHaveProperty('groups');
    });
});

// The tests below run the flows through the cache server and need it to accept the audience array.

const readerPolicy = (name: string, caches: string[]) =>
    sharedReaderPolicy(ISSUER, name, 'groups', READER_ROLE, caches);

const mainTenant = (stack: ZitadelStack): Tenant => ({
    id: stack.tenant,
    clientId: stack.idp.clientId(),
    owner: 'owner',
    asAdmin: stack.asAdmin,
});

const ownerRepository = (
    stack: ZitadelStack,
    withClientId: boolean,
    tenant: Tenant = mainTenant(stack),
    login?: string,
) =>
    sharedOwnerRepository(
        { ...stack, issuer: ISSUER, group: { claim: 'groups', value: READER_ROLE } },
        withClientId,
        tenant,
        login,
    );

let cli: { owner: Person; cache: string; toml: string } | undefined;

test.describe('the flows through the cache server', () => {
    test.skip(
        !SERVER_ACCEPTS_AUDIENCE_ARRAY,
        'the server under test takes one audience only (IDP_SPIKE_AUDIENCE_ARRAY is not set)',
    );

    test('9 an access policy matches the groups claim', async ({ stack }) => {
        await stack.asAdmin('POST', '/v1/tenant/access-policies', readerPolicy('readers', [stack.caches['Docs site']]));
        record('access policy', `groups=${READER_ROLE} was accepted`);
    });

    test('10 the app signs a member in through the browser, under the page lock-down', async ({ stack, browser }) => {
        const context = await browser.newContext({ ignoreHTTPSErrors: true });
        const page = await context.newPage();
        const violations = watchPolicy(page);
        const authorizations: URL[] = [];
        const tokenCalls: { status: number; cors: string | undefined }[] = [];
        page.on('request', (request) => {
            if (request.url().startsWith(`${ORIGIN}/oauth/v2/authorize?`)) {
                authorizations.push(new URL(request.url()));
            }
        });
        page.on('response', (response) => {
            if (response.url() === `${ORIGIN}${TOKEN}`) {
                tokenCalls.push({ status: response.status(), cors: response.headers()['access-control-allow-origin'] });
            }
        });

        await page.goto(`${stack.app.origin}/sign-in?tenant=${stack.tenant}`);
        await page.getByRole('button', { name: 'Sign in' }).click();
        await zitadelLogin(page);
        await expect(page).toHaveURL(`${stack.app.origin}/caches`);
        await expect(page.getByRole('rowheader', { name: 'Docs site' })).toBeVisible();
        const asked = authorizations.at(-1);
        expect(asked?.searchParams.get('code_challenge_method')).toBe('S256');
        expect(asked?.searchParams.get('client_id')).toBe(stack.idp.clientId());
        expect(asked?.searchParams.get('redirect_uri')).toBe(APP_REDIRECT(stack));
        expect(tokenCalls.map((call) => call.status)).toEqual([200]);
        record(
            'browser sign-in',
            `caches page reached; the token endpoint answered ${String(tokenCalls[0]?.status)} with access-control-allow-origin ${String(tokenCalls[0]?.cors)}`,
        );
        expect(violations, 'CSP and Trusted Types violations').toEqual([]);
        await context.close();
    });

    test('11 oxabl-cache join: loopback redirect, the ID token filed, an owner approves it', async ({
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
        await zitadelLogin(page);
        await expect(page.getByText('Signed in. You can close this tab.')).toBeVisible();
        const joined = await joining.done;
        expect(joined.code, joined.stderr).toBe(0);
        record('join', `exit 0, ${joined.stdout.trim().slice(0, 120)}`);

        const tokenFile = readFileSync(path.join(cli.owner.dir, 'token-path'), 'utf8');
        const unpinned = spawnSync(
            BINARY,
            ['approve', '--admit', `groups=${READER_ROLE}`, '--json', '--token-file', tokenFile, ...cli.owner.flags],
            { env: environment(cli.owner), encoding: 'utf8' },
        );
        expect(unpinned.status, 'approve refuses a client id the cache.toml does not pin').toBe(1);
        cli.owner.writeCacheToml(`${cli.toml}client_id = "${stack.idp.clientId()}"\n`);
        const approval = JSON.parse(
            run(cli.owner, ['approve', '--admit', `groups=${READER_ROLE}`], ['--json', '--token-file', tokenFile]),
        ) as { requests: { decision: string }[] };
        expect(approval.requests[0]?.decision, JSON.stringify(approval)).toBe('approved');
        record('approve', `the join request was approved by the claim rule groups=${READER_ROLE}`);
        const status = JSON.parse(run(reader, ['status'])) as { principal: { role: string } };
        expect(status.principal.role).toBe('reader');
        await context.close();
    });

    async function loginAndReadCaches(stack: ZitadelStack, browser: Browser, name: string): Promise<BrowserContext> {
        const person = newPerson(stack.dir, name, stack.caFile);
        person.writeCacheToml(cli?.toml ?? '');
        const login = start(person, ['login']);
        const [, complete] = await login.stderrMatch(/or open (\S+)/);
        const context = await browser.newContext({ ignoreHTTPSErrors: true });
        await approveDevice(await context.newPage(), complete ?? '');
        const ended = await login.done;
        expect(ended.code, ended.stderr).toBe(0);
        record('login by device grant', `exit 0, ${ended.stdout.trim()}`);
        const session = JSON.parse(readFileSync(path.join(person.dir, 'state', 'session', stack.tenant), 'utf8')) as {
            token: string;
        };
        const me = await fetch(`${stack.serverUrl}/v1/me`, { headers: { authorization: `Bearer ${session.token}` } });
        expect(me.status).toBe(200);
        const docs = await fetch(`${stack.serverUrl}/v1/caches/${stack.caches['Docs site']}`, {
            headers: { authorization: `Bearer ${session.token}` },
        });
        expect(docs.status, 'the groups policy grants read on the Docs site cache').toBe(200);
        const loggedOut = JSON.parse(run(person, ['logout'])) as { removed: boolean; revoked: boolean };
        expect(loggedOut).toEqual({ removed: true, revoked: true });
        return context;
    }

    test('12 oxabl-cache login by device grant works', async ({ stack, browser }) => {
        const context = await loginAndReadCaches(stack, browser, 'device');
        await context.close();
    });

    const WIZARD_APPLICATION = 'oxabl-wizard-spike';

    test('13 the wizard creates a tenant from a registration at Zitadel, and login and join work against it', async ({
        stack,
        browser,
    }) => {
        const hosted = await stack.startHostedApp();
        const context = await browser.newContext({ ignoreHTTPSErrors: true });
        const page = await context.newPage();
        const violations = watchPolicy(page);
        const authorizations: URL[] = [];
        page.on('request', (request) => {
            if (request.url().startsWith(`${ORIGIN}/oauth/v2/authorize?`)) {
                authorizations.push(new URL(request.url()));
            }
        });

        // The owner has a session at Zitadel already, so only prompt=login makes the test sign-in ask again.
        const other = await context.newPage();
        await other.goto(`${ORIGIN}/ui/v2/login/loginname`);
        await zitadelLogin(other);
        await other.close();
        const id = await openWizard(page, hosted);
        const base = `${hosted.origin}/orgs/${id}`;
        await confirmPassword(page, hosted);
        await page.goto(`${base}/identity-provider`);
        await page.getByLabel('Identity provider', { exact: true }).selectOption('other');

        // Register the application from the page's own values.
        const shown = await page.locator('[data-provider=other] code').allInnerTexts();
        const redirectUris = shown.filter((text) => text.endsWith('/sign-in/callback') || text.endsWith('/callback'));
        const webOrigins = shown.filter((text) => text === hosted.origin);
        expect(redirectUris, 'the page shows the redirect address and the loopback address').toEqual([
            `${base}/sign-in/callback`,
            LOOPBACK,
        ]);
        expect(webOrigins, 'the page shows the web origin').toEqual([hosted.origin]);
        const registered = await stack.idp.addApplication(WIZARD_APPLICATION, {
            ...settings(stack),
            redirectUris,
            additionalOrigins: webOrigins,
        });
        await page.getByLabel('Issuer', { exact: true }).fill(ISSUER);
        await page.getByLabel('Client id', { exact: true }).fill(registered.clientId);
        await page.getByRole('button', { name: 'Continue to the test sign-in' }).click();
        await expect(page.locator('[data-state=test]')).toBeVisible();

        await page.getByRole('button', { name: 'Sign in with the identity provider' }).click();
        await zitadelLogin(page);
        await expect(page.locator('[data-state=preview]')).toBeVisible();
        const asked = authorizations.filter((url) => url.searchParams.get('client_id') === registered.clientId).at(-1);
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
        expect(loginTable).toContain(`client_id = "${registered.clientId}"`);
        record('wizard against Zitadel', `tenant ${tenant} created for ${id}`);

        // The owner is the tenant's administrator at Zitadel's own ID token.
        const { idToken } = await loopbackIdToken(stack.idp.ca, browser, registered.clientId);
        const opened = await fetch(`${stack.serverUrl}/v1/auth/oidc`, {
            method: 'POST',
            headers: { 'content-type': 'application/json' },
            body: JSON.stringify({ tenant, id_token: idToken }),
        });
        expect(opened.status, 'the wizard application signs in to the new tenant').toBe(200);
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
        const target: Tenant = { id: tenant, clientId: registered.clientId, owner: 'wizard-owner', asAdmin: asOwner };
        const repository = await ownerRepository(stack, true, target, `\n${loginTable}`);

        const joiner = newPerson(stack.dir, 'wizard-joiner', stack.caFile);
        joiner.writeCacheToml(repository.toml);
        const joining = start(joiner, ['join']);
        const [, signInUrl] = await joining.stderrMatch(/Sign in at: (\S+)/);
        expect(signInUrl).toContain(`client_id=${registered.clientId}`);
        const joinContext = await browser.newContext({ ignoreHTTPSErrors: true });
        const joinPage = await joinContext.newPage();
        await joinPage.goto(signInUrl ?? '');
        await zitadelLogin(joinPage);
        await expect(joinPage.getByText('Signed in. You can close this tab.')).toBeVisible();
        const joined = await joining.done;
        expect(joined.code, joined.stderr).toBe(0);
        record('wizard tenant: join', `exit 0, ${joined.stdout.trim().slice(0, 120)}`);
        await joinContext.close();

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

    test.describe('each setting of the registration breaks its flow', () => {
        test.afterEach(async ({ stack }) => {
            await stack.idp.updateApplication(stack.idp.application(), settings(stack));
        });

        test('F no redirect address: the browser sign-in stops at Zitadel', async ({ stack, browser }) => {
            await stack.idp.updateApplication(stack.idp.application(), settings(stack, { redirectUris: [LOOPBACK] }));
            const context = await browser.newContext({ ignoreHTTPSErrors: true });
            const page = await context.newPage();
            await page.goto(`${stack.app.origin}/sign-in?tenant=${stack.tenant}`);
            await page.getByRole('button', { name: 'Sign in' }).click();
            await expect(page.getByText(/redirect_uri is missing in the client configuration/)).toBeVisible();
            record(
                'break: no redirect address, in the browser',
                'Zitadel shows "redirect_uri is missing in the client configuration"',
            );
            await context.close();
        });

        test('G no loopback address: join stops at Zitadel', async ({ stack, browser }) => {
            await stack.idp.updateApplication(
                stack.idp.application(),
                settings(stack, { redirectUris: [APP_REDIRECT(stack)] }),
            );
            const person = newPerson(stack.dir, 'no-loopback', stack.caFile);
            person.writeCacheToml(cli?.toml ?? '');
            const joining = start(person, ['join']);
            const [, signInUrl] = await joining.stderrMatch(/Sign in at: (\S+)/);
            const context = await browser.newContext({ ignoreHTTPSErrors: true });
            const page = await context.newPage();
            await page.goto(signInUrl ?? '');
            await expect(page.getByText(/redirect_uri is missing in the client configuration/)).toBeVisible();
            record(
                'break: no loopback address, in join',
                'Zitadel shows the error; the CLI keeps waiting for a callback',
            );
            joining.kill();
            await context.close();
        });

        test('H no device grant: login is refused', async ({ stack, browser }) => {
            await stack.idp.updateApplication(stack.idp.application(), settings(stack, { deviceGrant: false }));
            const person = newPerson(stack.dir, 'no-device', stack.caFile);
            person.writeCacheToml(cli?.toml ?? '');
            const login = start(person, ['login']);
            const [, complete] = await login.stderrMatch(/or open (\S+)/);
            const context = await browser.newContext({ ignoreHTTPSErrors: true });
            await approveDevice(await context.newPage(), complete ?? '');
            const ended = await login.done;
            record('break: no device grant, in login', `exit ${String(ended.code)}: ${ended.stderr.trim()}`);
            expect(ended.code).not.toBe(0);
            await context.close();
        });
    });
});
