import { execFileSync, spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { httpsCall } from './http';
import type { IdpSetup } from './idp';

/** The release the spike ran against: v4.21.0 (2026-12-01), each image pinned by its manifest-list digest. */
export const ZITADEL_IMAGE =
    'ghcr.io/zitadel/zitadel@sha256:07029b6b0690a089f4f518f6c0ef8a9b9ec30045a2514af139de4170e7b933c4';
export const LOGIN_IMAGE =
    'ghcr.io/zitadel/zitadel-login@sha256:1a549d603810df9086c54b95c30f2d1a9e38f7e85a8dc30aa650f18eb5dcf24c';
/** PostgreSQL 17.10, the version the release's own compose file pins. */
export const POSTGRES_IMAGE = 'postgres@sha256:742f40ea20b9ff2ff31db5458d127452988a2164df9e17441e191f3b72252193';
/** Terminates TLS with the test authority's certificate and routes the login pages and the API, as the release's compose file does with its proxy. */
export const PROXY_IMAGE = 'nginx@sha256:5616878291a2eed594aee8db4dade5878cf7edcb475e59193904b198d9b830de';

export const PREFIX = 'oxabl-idp-spike-zitadel';
const NETWORK = PREFIX;
export const CONTAINERS = [`${PREFIX}-proxy`, `${PREFIX}-login`, `${PREFIX}-api`, `${PREFIX}-db`] as const;
const [PROXY, LOGIN, API, DB] = CONTAINERS;

export const HOST = 'zitadel.localhost';
/** The cache server fetches issuer documents on port 443 only, so the proxy is published there. */
export const PORT = 443;
export const ORIGIN = `https://${HOST}`;
/** Zitadel's issuer is its origin, with no trailing slash. */
export const ISSUER = ORIGIN;
export const USER = {
    username: 'ada',
    password: 'Ada-Spike-Passw0rd!',
    email: 'ada@example.com',
} as const;
/** The role the test user holds; the action below turns the user's roles into the top-level `groups` claim. */
export const READER_ROLE = 'oxabl-readers';

const READY_TIMEOUT_MS = 240_000;
const PROJECT_NAME = 'oxabl-cache';
const APPLICATION_NAME = 'oxabl-cache-app';

function docker(args: string[]): string {
    return execFileSync('docker', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
}

/** The last lines a container wrote to stdout and stderr. */
function logsOf(name: string, lines = 40): string {
    const found = spawnSync('docker', ['logs', '--tail', String(lines), name], { encoding: 'utf8' });
    return `${found.stdout}${found.stderr}`;
}

/** The names of this spike's containers and networks that exist, so the harness never touches one it did not start. */
export function leftovers(): string[] {
    const containers = docker(['ps', '-a', '--filter', `name=^${PREFIX}-`, '--format', '{{.Names}}']);
    const networks = docker(['network', 'ls', '--filter', `name=^${PREFIX}$`, '--format', '{{.Name}}']);
    return `${containers}\n${networks}`.split('\n').filter((name) => name !== '');
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Retries `attempt` until it stops throwing. */
async function waitFor(what: string, attempt: () => unknown): Promise<void> {
    const deadline = Date.now() + READY_TIMEOUT_MS;
    for (;;) {
        try {
            attempt();
            return;
        } catch (error) {
            if (Date.now() > deadline) {
                throw new Error(`${what} was not ready in ${String(READY_TIMEOUT_MS)} ms: ${String(error)}`);
            }
            await sleep(500);
        }
    }
}

/** What the registration of one application holds; every field is one the wizard's text names. */
export interface ApplicationSettings {
    /** `native` is Zitadel's Native application, `user-agent` its User Agent application (a browser app). */
    readonly kind: 'native' | 'user-agent';
    readonly redirectUris: readonly string[];
    /** Zitadel's "additional origins": origins that may call the token endpoint from a browser. */
    readonly additionalOrigins: readonly string[];
    readonly deviceGrant: boolean;
    /** Development mode allows `http` redirect addresses and glob patterns. */
    readonly devMode: boolean;
    /** Whether the application puts the roles claim (`urn:zitadel:iam:org:project:roles`) in its ID tokens. */
    readonly rolesInIdToken: boolean;
}

export interface Application {
    readonly appId: string;
    readonly clientId: string;
}

export interface Zitadel {
    readonly ca: Buffer;
    /** The project's id, once `configure` ran. */
    readonly projectId: () => string;
    /** The user's id: the `sub` of every token the user's sign-ins make. */
    readonly userId: () => string;
    /** The application `configure` made. */
    readonly application: () => Application;
    /** Its client id. */
    readonly clientId: () => string;
    /** Creates the project (with "assert roles on authentication" on), the role, the user with its grant and one application. */
    readonly configure: (settings: ApplicationSettings) => Promise<Application>;
    /** Adds the action that turns the user's roles into the top-level `groups` claim of ID tokens; a second call does nothing. */
    readonly addGroupsAction: () => Promise<void>;
    /** Sets the project's "assert roles on authentication". */
    readonly setRoleAssertion: (on: boolean) => Promise<void>;
    /** Registers another application in the project. */
    readonly addApplication: (name: string, settings: ApplicationSettings) => Promise<Application>;
    /** Replaces the settings of an application; the same settings again change nothing. */
    readonly updateApplication: (application: Application, settings: ApplicationSettings) => Promise<void>;
    /** A call to Zitadel's management API as its administrator. */
    readonly manage: (method: string, route: string, body?: unknown) => Promise<unknown>;
    readonly stop: () => void;
}

const NGINX_CONF = `events { worker_connections 256; }
http {
    server {
        listen 443 ssl;
        http2 on;
        server_name ${HOST};
        ssl_certificate /certs/tls.crt;
        ssl_certificate_key /certs/tls.key;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto https;
        proxy_set_header X-Forwarded-Host $host;
        proxy_buffer_size 32k;
        proxy_buffers 8 32k;
        location = / {
            proxy_pass http://${LOGIN}:3000/ui/v2/login/;
        }
        location /ui/v2/login {
            proxy_pass http://${LOGIN}:3000;
        }
        location / {
            proxy_pass http://${API}:8080;
        }
    }
}
`;

function applicationBody(settings: ApplicationSettings) {
    return {
        redirectUris: settings.redirectUris,
        responseTypes: ['OIDC_RESPONSE_TYPE_CODE'],
        grantTypes: [
            'OIDC_GRANT_TYPE_AUTHORIZATION_CODE',
            ...(settings.deviceGrant ? ['OIDC_GRANT_TYPE_DEVICE_CODE'] : []),
        ],
        appType: settings.kind === 'native' ? 'OIDC_APP_TYPE_NATIVE' : 'OIDC_APP_TYPE_USER_AGENT',
        authMethodType: 'OIDC_AUTH_METHOD_TYPE_NONE',
        postLogoutRedirectUris: [],
        version: 'OIDC_VERSION_1_0',
        devMode: settings.devMode,
        accessTokenType: 'OIDC_TOKEN_TYPE_BEARER',
        accessTokenRoleAssertion: false,
        idTokenRoleAssertion: settings.rolesInIdToken,
        idTokenUserinfoAssertion: true,
        additionalOrigins: settings.additionalOrigins,
    };
}

/** The action that adds the user's role keys as the top-level `groups` claim. */
const GROUPS_ACTION = `function groups(ctx, api) {
  if (ctx.v1.user.grants == undefined || ctx.v1.user.grants.count == 0) {
    return;
  }
  var keys = [];
  ctx.v1.user.grants.grants.forEach(function (grant) {
    grant.roles.forEach(function (role) {
      keys.push(role);
    });
  });
  api.v1.claims.setClaim('groups', keys);
}`;

/**
 * Starts Zitadel with its PostgreSQL database, its login pages and a TLS proxy, from the
 * certificate the test authority issued for `zitadel.localhost`, and waits until it answers. The
 * certificate files must be readable by the proxy's user. The one volume is anonymous (the first-instance tokens) and goes with its container.
 */
export async function startZitadel(certificateFile: string, keyFile: string, ca: Buffer): Promise<Zitadel> {
    const present = leftovers();
    if (present.length > 0) {
        throw new Error(`${present.join(', ')} exist: remove them first, they are not this run's`);
    }
    const dir = path.dirname(certificateFile);
    const secret = (bytes: number) => randomBytes(bytes).toString('hex');
    const databasePassword = secret(12);
    const masterKey = secret(16);
    const nginxConf = path.join(dir, 'zitadel-nginx.conf');
    writeFileSync(nginxConf, NGINX_CONF);
    const stop = (): void => {
        for (const name of CONTAINERS) {
            try {
                docker(['rm', '-f', '-v', name]);
            } catch {
                // Not created, or already gone.
            }
        }
        try {
            docker(['network', 'rm', NETWORK]);
        } catch {
            // Not created, or already gone.
        }
    };
    try {
        docker(['network', 'create', NETWORK]);
        docker([
            'run',
            '-d',
            '--name',
            DB,
            '--network',
            NETWORK,
            '--tmpfs',
            '/var/lib/postgresql/data',
            '-e',
            `POSTGRES_PASSWORD=${databasePassword}`,
            '-e',
            'POSTGRES_DB=zitadel',
            POSTGRES_IMAGE,
        ]);
        await waitFor('the database', () => docker(['exec', DB, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres']));
        docker([
            'run',
            '-d',
            '--name',
            API,
            '--network',
            NETWORK,
            '--user',
            '0',
            '-v',
            '/zitadel/bootstrap',
            '-e',
            'ZITADEL_PORT=8080',
            '-e',
            `ZITADEL_EXTERNALDOMAIN=${HOST}`,
            '-e',
            `ZITADEL_EXTERNALPORT=${String(PORT)}`,
            '-e',
            'ZITADEL_EXTERNALSECURE=true',
            '-e',
            'ZITADEL_TLS_ENABLED=false',
            '-e',
            `ZITADEL_DATABASE_POSTGRES_DSN=postgresql://postgres:${databasePassword}@${DB}:5432/zitadel?sslmode=disable`,
            '-e',
            'ZITADEL_FIRSTINSTANCE_ORG_HUMAN_PASSWORDCHANGEREQUIRED=false',
            '-e',
            'ZITADEL_FIRSTINSTANCE_LOGINCLIENTPATPATH=/zitadel/bootstrap/login-client.pat',
            '-e',
            'ZITADEL_FIRSTINSTANCE_ORG_LOGINCLIENT_MACHINE_USERNAME=login-client',
            '-e',
            'ZITADEL_FIRSTINSTANCE_ORG_LOGINCLIENT_MACHINE_NAME=Login client',
            '-e',
            'ZITADEL_FIRSTINSTANCE_ORG_LOGINCLIENT_PAT_EXPIRATIONDATE=2099-01-01T00:00:00Z',
            '-e',
            'ZITADEL_FIRSTINSTANCE_PATPATH=/zitadel/bootstrap/admin.pat',
            '-e',
            'ZITADEL_FIRSTINSTANCE_ORG_MACHINE_MACHINE_USERNAME=spike-admin',
            '-e',
            'ZITADEL_FIRSTINSTANCE_ORG_MACHINE_MACHINE_NAME=Spike administrator',
            '-e',
            'ZITADEL_FIRSTINSTANCE_ORG_MACHINE_PAT_EXPIRATIONDATE=2099-01-01T00:00:00Z',
            '-e',
            'ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_REQUIRED=true',
            '-e',
            `ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_BASEURI=${ORIGIN}/ui/v2/login/`,
            '-e',
            `ZITADEL_OIDC_DEFAULTLOGINURLV2=${ORIGIN}/ui/v2/login/login?authRequest=`,
            '-e',
            `ZITADEL_OIDC_DEFAULTLOGOUTURLV2=${ORIGIN}/ui/v2/login/logout?post_logout_redirect=`,
            '-e',
            `ZITADEL_SAML_DEFAULTLOGINURLV2=${ORIGIN}/ui/v2/login/login?samlRequest=`,
            ZITADEL_IMAGE,
            'start-from-init',
            '--masterkey',
            masterKey,
        ]);

        // The first-instance setup writes the two tokens; the login pages need the first one.
        const copy = (file: string): string => {
            const target = path.join(dir, file);
            docker(['cp', `${API}:/zitadel/bootstrap/${file}`, target]);
            return readFileSync(target, 'utf8').trim();
        };
        const deadline = Date.now() + READY_TIMEOUT_MS;
        let loginToken = '';
        let adminToken = '';
        while (Date.now() < deadline && (loginToken === '' || adminToken === '')) {
            try {
                loginToken = copy('login-client.pat');
                adminToken = copy('admin.pat');
            } catch {
                if (docker(['inspect', '-f', '{{.State.Running}}', API]).trim() !== 'true') {
                    throw new Error(`the Zitadel container stopped:\n${logsOf(API)}`);
                }
                await sleep(1000);
            }
        }
        if (loginToken === '' || adminToken === '') {
            throw new Error(`Zitadel wrote no first-instance token in time:\n${logsOf(API)}`);
        }

        docker([
            'run',
            '-d',
            '--name',
            LOGIN,
            '--network',
            NETWORK,
            '--user',
            '0',
            '-e',
            `ZITADEL_API_URL=http://${API}:8080`,
            '-e',
            'NEXT_PUBLIC_BASE_PATH=/ui/v2/login',
            '-e',
            `ZITADEL_SERVICE_USER_TOKEN=${loginToken}`,
            '-e',
            `ZITADEL_SESSION_COOKIE_SECRET=${secret(24)}`,
            '-e',
            `CUSTOM_REQUEST_HEADERS=Host:${HOST},X-Forwarded-Proto:https`,
            LOGIN_IMAGE,
        ]);
        docker([
            'run',
            '-d',
            '--name',
            PROXY,
            '--network',
            NETWORK,
            '-p',
            `127.0.0.1:${String(PORT)}:443`,
            '-v',
            `${certificateFile}:/certs/tls.crt:ro`,
            '-v',
            `${keyFile}:/certs/tls.key:ro`,
            '-v',
            `${nginxConf}:/etc/nginx/nginx.conf:ro`,
            PROXY_IMAGE,
        ]);
        await waitUntilReady(ca, [
            ['/.well-known/openid-configuration', {}],
            ['/ui/v2/login/healthy', {}],
            // The API's own gateway answers a little after the issuer's document does.
            ['/management/v1/healthz', { authorization: `Bearer ${adminToken}` }],
        ]);

        return withAdmin(ca, adminToken, stop);
    } catch (error) {
        stop();
        throw error;
    }
}

async function waitUntilReady(
    ca: Buffer,
    routes: readonly (readonly [string, Record<string, string>])[],
): Promise<void> {
    const deadline = Date.now() + READY_TIMEOUT_MS;
    for (const [route, headers] of routes) {
        for (;;) {
            try {
                if ((await httpsCall(ca, HOST, PORT, 'GET', route, headers)).status === 200) {
                    break;
                }
            } catch {
                // Not listening yet.
            }
            if (Date.now() > deadline) {
                throw new Error(`Zitadel did not answer ${route} in ${String(READY_TIMEOUT_MS)} ms:\n${logs()}`);
            }
            await sleep(500);
        }
    }
}

function logs(): string {
    return CONTAINERS.map((name) => `--- ${name}\n${logsOf(name, 25)}`).join('\n');
}

/**
 * A form POST to an endpoint of the provider, as a client outside the browser sends it, or, with
 * `origin`, as a browser at that origin does: `allowOrigin` is then the answer's CORS header.
 */
export async function postForm(
    ca: Buffer,
    route: string,
    form: Record<string, string>,
    origin?: string,
): Promise<{ status: number; json: Record<string, unknown>; allowOrigin: string | undefined }> {
    const body = new URLSearchParams(form).toString();
    const answer = await httpsCall(
        ca,
        HOST,
        PORT,
        'POST',
        route,
        {
            'content-type': 'application/x-www-form-urlencoded',
            'content-length': String(Buffer.byteLength(body)),
            ...(origin === undefined ? {} : { origin }),
        },
        body,
    );
    const allowed = answer.headers['access-control-allow-origin'];
    return {
        status: answer.status,
        json: JSON.parse(answer.body) as Record<string, unknown>,
        allowOrigin: Array.isArray(allowed) ? allowed[0] : allowed,
    };
}

/** The `access-control-allow-origin` header of a GET to `route` from a browser at `origin`. */
export async function getFrom(ca: Buffer, route: string, origin: string): Promise<string | undefined> {
    const answer = await httpsCall(ca, HOST, PORT, 'GET', route, { origin });
    const allowed = answer.headers['access-control-allow-origin'];
    return Array.isArray(allowed) ? allowed[0] : allowed;
}

/** The provider's discovery document. */
export async function discovery(ca: Buffer): Promise<Record<string, unknown>> {
    const answer = await httpsCall(ca, HOST, PORT, 'GET', '/.well-known/openid-configuration', {});
    return JSON.parse(answer.body) as Record<string, unknown>;
}

/** An authorization request with PKCE as a browser would send it, without following the redirect. */
export async function authorize(
    ca: Buffer,
    clientId: string,
    redirectUri: string,
    extra: Record<string, string> = {},
): Promise<{ status: number; location: string | undefined; body: string }> {
    // An empty value leaves the parameter out.
    const query = new URLSearchParams(
        Object.entries({
            response_type: 'code',
            client_id: clientId,
            redirect_uri: redirectUri,
            scope: 'openid profile email',
            state: 'state',
            code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
            code_challenge_method: 'S256',
            ...extra,
        }).filter(([, value]) => value !== ''),
    );
    const answer = await httpsCall(ca, HOST, PORT, 'GET', `/oauth/v2/authorize?${query.toString()}`, {});
    const location = answer.headers['location'];
    return { status: answer.status, location: Array.isArray(location) ? location[0] : location, body: answer.body };
}

function withAdmin(ca: Buffer, token: string, stop: () => void): Zitadel {
    const manage = async (method: string, route: string, body?: unknown): Promise<unknown> => {
        const payload = body === undefined ? undefined : JSON.stringify(body);
        const answer = await httpsCall(
            ca,
            HOST,
            PORT,
            method,
            route,
            {
                authorization: `Bearer ${token}`,
                ...(payload === undefined
                    ? {}
                    : { 'content-type': 'application/json', 'content-length': String(Buffer.byteLength(payload)) }),
            },
            payload,
        );
        if (answer.status >= 400) {
            throw new Error(`${method} ${route} answered ${String(answer.status)}: ${answer.body}`);
        }
        return answer.body === '' ? null : (JSON.parse(answer.body) as unknown);
    };
    let project: string | undefined;
    let user: string | undefined;
    let main: Application | undefined;
    let actionAdded = false;
    const configured = <T>(value: T | undefined): T => {
        if (value === undefined) {
            throw new Error('configure has not run');
        }
        return value;
    };
    const projectId = (): string => configured(project);
    const putProject = (assertion: boolean) =>
        manage('PUT', `/management/v1/projects/${projectId()}`, {
            name: PROJECT_NAME,
            projectRoleAssertion: assertion,
            projectRoleCheck: false,
        });
    const addApplication = async (name: string, settings: ApplicationSettings): Promise<Application> => {
        const created = (await manage('POST', `/management/v1/projects/${projectId()}/apps/oidc`, {
            name,
            ...applicationBody(settings),
        })) as { appId: string; clientId: string };
        return { appId: created.appId, clientId: created.clientId };
    };
    return {
        ca,
        projectId,
        userId: () => configured(user),
        application: () => configured(main),
        clientId: () => configured(main).clientId,
        manage,
        addApplication,
        setRoleAssertion: async (on) => {
            await putProject(on);
        },
        addGroupsAction: async () => {
            if (actionAdded) {
                return;
            }
            actionAdded = true;
            const action = (await manage('POST', '/management/v1/actions', {
                name: 'groups',
                script: GROUPS_ACTION,
                timeout: '10s',
                allowedToFail: false,
            })) as { id: string };
            // Flow 2 is "complement token"; trigger 4 is "pre userinfo creation", which fills the ID token.
            await manage('POST', '/management/v1/flows/2/trigger/4', { actionIds: [action.id] });
        },
        updateApplication: async (application, settings) => {
            try {
                await manage(
                    'PUT',
                    `/management/v1/projects/${projectId()}/apps/${application.appId}/oidc_config`,
                    applicationBody(settings),
                );
            } catch (error) {
                // Zitadel answers 400 when nothing differs from what is stored.
                if (!String(error).includes('No changes')) {
                    throw error;
                }
            }
        },
        configure: async (settings) => {
            const created = (await manage('POST', '/management/v1/projects', {
                name: PROJECT_NAME,
                projectRoleAssertion: true,
                projectRoleCheck: false,
            })) as { id: string };
            project = created.id;
            await manage('POST', `/management/v1/projects/${project}/roles`, {
                roleKey: READER_ROLE,
                displayName: 'Readers',
            });
            const human = (await manage('POST', '/v2/users/human', {
                username: USER.username,
                profile: { givenName: 'Ada', familyName: 'Lovelace' },
                email: { email: USER.email, isVerified: true },
                password: { password: USER.password, changeRequired: false },
            })) as { userId: string };
            user = human.userId;
            await manage('POST', `/management/v1/users/${user}/grants`, {
                projectId: project,
                roleKeys: [READER_ROLE],
            });
            main = await addApplication(APPLICATION_NAME, settings);
            return main;
        },
        stop,
    };
}

export const zitadelSetup: IdpSetup<Zitadel> = {
    host: HOST,
    issuer: ISSUER,
    clientId: (zitadel) => zitadel.clientId(),
    start: startZitadel,
};
