import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { request } from 'node:https';
import type { IdpSetup } from './idp';

/** The release the spike ran against: 26.8.2, pinned by its manifest-list digest. */
export const KEYCLOAK_IMAGE =
    'quay.io/keycloak/keycloak@sha256:7e66a96e4739239070aeaf72e4c5decf0f7f682cfc725b9f7ea2b336eaba38b3';
export const CONTAINER = 'oxabl-idp-spike-keycloak';
export const HOST = 'keycloak.localhost';
/** The cache server fetches issuer documents on port 443 only, so Keycloak is published there. */
export const PORT = 443;
const CONTAINER_PORT = 8443;
export const ORIGIN = `https://${HOST}`;
export const REALM = 'oxabl';
export const ISSUER = `${ORIGIN}/realms/${REALM}`;
export const CLIENT_ID = 'oxabl-cache-app';
export const USER = { username: 'ada', password: 'ada-spike-password', email: 'ada@example.com' } as const;
const READERS_GROUP = 'oxabl-readers';

const READY_TIMEOUT_MS = 120_000;

/** What the registration of the one client holds; every field is one the wizard's text names. */
export interface ClientSettings {
    readonly redirectUris: readonly string[];
    readonly webOrigins: readonly string[];
    /** `S256` makes Keycloak refuse an authorization request without a PKCE challenge. */
    readonly pkce: 'S256' | 'off';
    readonly deviceGrant: boolean;
    /** `false` makes Keycloak ask for a client secret at the token endpoint. */
    readonly publicClient: boolean;
}

export interface Keycloak {
    readonly ca: Buffer;
    /** Creates the realm, the user, the group and the one client. */
    readonly configure: (client: ClientSettings) => Promise<void>;
    /** Registers another client in the realm, as an owner does for the wizard's new tenant. */
    readonly addClient: (clientId: string, client: ClientSettings) => Promise<void>;
    /** Replaces the client's settings. */
    readonly updateClient: (client: ClientSettings) => Promise<void>;
    /** Adds the group claim and the realm roles claim to a client's ID tokens (the app's client by default). */
    readonly addClaimMappers: (clientId?: string) => Promise<void>;
    /** Adds the realm roles mapper with Keycloak's own claim name, `realm_access.roles`, to the ID token. */
    readonly addNestedRolesMapper: () => Promise<void>;
    readonly stop: () => void;
}

function docker(args: string[]): string {
    return execFileSync('docker', args, { encoding: 'utf8' });
}

/** Whether a container of this name exists, so the harness never touches one it did not start. */
function containerExists(): boolean {
    return docker(['ps', '-a', '--filter', `name=^${CONTAINER}$`, '--format', '{{.ID}}']).trim() !== '';
}

function call(
    ca: Buffer,
    method: string,
    path: string,
    headers: Record<string, string>,
    body?: string,
): Promise<{ status: number; body: string; headers: Record<string, string | string[] | undefined> }> {
    return new Promise((resolve, reject) => {
        const outgoing = request(
            { host: '127.0.0.1', port: PORT, servername: HOST, ca, method, path, headers },
            (answer) => {
                const chunks: Buffer[] = [];
                answer.on('data', (chunk: Buffer) => chunks.push(chunk));
                answer.on('end', () =>
                    resolve({
                        status: answer.statusCode ?? 0,
                        body: Buffer.concat(chunks).toString('utf8'),
                        headers: answer.headers,
                    }),
                );
            },
        );
        outgoing.on('error', reject);
        outgoing.end(body);
    });
}

async function waitUntilReady(ca: Buffer): Promise<void> {
    const deadline = Date.now() + READY_TIMEOUT_MS;
    while (Date.now() < deadline) {
        try {
            const answer = await call(ca, 'GET', '/realms/master/.well-known/openid-configuration', { host: HOST });
            if (answer.status === 200) {
                return;
            }
        } catch {
            // Not listening yet.
        }
        await new Promise((resolve) => setTimeout(resolve, 500));
    }
    throw new Error(
        `Keycloak did not answer in ${String(READY_TIMEOUT_MS)} ms:\n${docker(['logs', '--tail', '40', CONTAINER])}`,
    );
}

/** A form POST to an endpoint of the realm, as a client outside the browser sends it. */
export async function postForm(
    ca: Buffer,
    endpoint: 'token' | 'device',
    form: Record<string, string>,
): Promise<{ status: number; json: Record<string, unknown> }> {
    const body = new URLSearchParams(form).toString();
    const route = endpoint === 'token' ? 'token' : 'auth/device';
    const answer = await call(
        ca,
        'POST',
        `/realms/${REALM}/protocol/openid-connect/${route}`,
        {
            host: HOST,
            'content-type': 'application/x-www-form-urlencoded',
            'content-length': String(Buffer.byteLength(body)),
        },
        body,
    );
    return { status: answer.status, json: JSON.parse(answer.body) as Record<string, unknown> };
}

function attributes(client: ClientSettings): Record<string, string> {
    return {
        'oauth2.device.authorization.grant.enabled': String(client.deviceGrant),
        ...(client.pkce === 'S256' ? { 'pkce.code.challenge.method': 'S256' } : { 'pkce.code.challenge.method': '' }),
    };
}

/** The registration, as the wizard's text describes it. */
function clientBody(client: ClientSettings, clientId: string = CLIENT_ID) {
    return {
        clientId,
        protocol: 'openid-connect',
        publicClient: client.publicClient,
        standardFlowEnabled: true,
        directAccessGrantsEnabled: false,
        implicitFlowEnabled: false,
        serviceAccountsEnabled: false,
        redirectUris: client.redirectUris,
        webOrigins: client.webOrigins,
        attributes: attributes(client),
    };
}

/**
 * Starts Keycloak with TLS of its own, from the certificate the test authority issued for
 * `keycloak.localhost`, and waits until it answers. The certificate files must be readable by the
 * container's user.
 */
export async function startKeycloak(certificateFile: string, keyFile: string, ca: Buffer): Promise<Keycloak> {
    if (containerExists()) {
        throw new Error(`a container named ${CONTAINER} exists: remove it first, it is not this run's`);
    }
    const adminPassword = randomBytes(18).toString('hex');
    docker([
        'run',
        '-d',
        '--name',
        CONTAINER,
        '-p',
        `127.0.0.1:${String(PORT)}:${String(CONTAINER_PORT)}`,
        '-v',
        `${certificateFile}:/certs/tls.crt:ro`,
        '-v',
        `${keyFile}:/certs/tls.key:ro`,
        '-e',
        'KC_BOOTSTRAP_ADMIN_USERNAME=admin',
        '-e',
        `KC_BOOTSTRAP_ADMIN_PASSWORD=${adminPassword}`,
        KEYCLOAK_IMAGE,
        'start',
        `--https-port=${String(CONTAINER_PORT)}`,
        '--https-certificate-file=/certs/tls.crt',
        '--https-certificate-key-file=/certs/tls.key',
        `--hostname=${ORIGIN}`,
        '--http-enabled=false',
    ]);
    await waitUntilReady(ca);

    const admin = async (method: string, path: string, body?: unknown): Promise<{ status: number; body: string }> => {
        const form = new URLSearchParams({
            grant_type: 'password',
            client_id: 'admin-cli',
            username: 'admin',
            password: adminPassword,
        }).toString();
        const login = await call(
            ca,
            'POST',
            '/realms/master/protocol/openid-connect/token',
            {
                host: HOST,
                'content-type': 'application/x-www-form-urlencoded',
                'content-length': String(Buffer.byteLength(form)),
            },
            form,
        );
        const token = (JSON.parse(login.body) as { access_token: string }).access_token;
        const payload = body === undefined ? undefined : JSON.stringify(body);
        const answer = await call(
            ca,
            method,
            `/admin/realms${path}`,
            {
                host: HOST,
                authorization: `Bearer ${token}`,
                ...(payload === undefined
                    ? {}
                    : { 'content-type': 'application/json', 'content-length': String(Buffer.byteLength(payload)) }),
            },
            payload,
        );
        if (answer.status >= 400) {
            throw new Error(`${method} ${path} answered ${String(answer.status)}: ${answer.body}`);
        }
        return answer;
    };
    const clientUuid = async (clientId: string = CLIENT_ID): Promise<string> => {
        const found = JSON.parse((await admin('GET', `/${REALM}/clients?clientId=${clientId}`)).body) as {
            id: string;
        }[];
        const first = found[0];
        if (first === undefined) {
            throw new Error('the client does not exist');
        }
        return first.id;
    };
    const idTokenMapper = (name: string, type: string, config: Record<string, string>) => ({
        name,
        protocol: 'openid-connect',
        protocolMapper: type,
        config: { 'id.token.claim': 'true', 'access.token.claim': 'false', 'userinfo.token.claim': 'false', ...config },
    });

    return {
        ca,
        configure: async (client) => {
            await admin('POST', '', { realm: REALM, enabled: true });
            await admin('POST', `/${REALM}/groups`, { name: READERS_GROUP });
            await admin('POST', `/${REALM}/roles`, { name: 'reader' });
            await admin('POST', `/${REALM}/users`, {
                username: USER.username,
                email: USER.email,
                emailVerified: true,
                firstName: 'Ada',
                lastName: 'Lovelace',
                enabled: true,
                credentials: [{ type: 'password', value: USER.password, temporary: false }],
            });
            const users = JSON.parse((await admin('GET', `/${REALM}/users?username=${USER.username}`)).body) as {
                id: string;
            }[];
            const groups = JSON.parse((await admin('GET', `/${REALM}/groups?search=${READERS_GROUP}`)).body) as {
                id: string;
            }[];
            const role = JSON.parse((await admin('GET', `/${REALM}/roles/reader`)).body) as {
                id: string;
                name: string;
            };
            const [user, group] = [users[0], groups[0]];
            if (user === undefined || group === undefined) {
                throw new Error('the user or the group was not created');
            }
            await admin('PUT', `/${REALM}/users/${user.id}/groups/${group.id}`);
            await admin('POST', `/${REALM}/users/${user.id}/role-mappings/realm`, [role]);
            await admin('POST', `/${REALM}/clients`, clientBody(client));
        },
        addClient: async (clientId, client) => {
            await admin('POST', `/${REALM}/clients`, clientBody(client, clientId));
        },
        updateClient: async (client) => {
            await admin('PUT', `/${REALM}/clients/${await clientUuid()}`, clientBody(client));
        },
        addClaimMappers: async (clientId = CLIENT_ID) => {
            const id = await clientUuid(clientId);
            await admin(
                'POST',
                `/${REALM}/clients/${id}/protocol-mappers/models`,
                idTokenMapper('groups', 'oidc-group-membership-mapper', {
                    'claim.name': 'groups',
                    'full.path': 'true',
                    'jsonType.label': 'String',
                }),
            );
            await admin(
                'POST',
                `/${REALM}/clients/${id}/protocol-mappers/models`,
                idTokenMapper('roles', 'oidc-usermodel-realm-role-mapper', {
                    'claim.name': 'roles',
                    multivalued: 'true',
                    'jsonType.label': 'String',
                }),
            );
        },
        addNestedRolesMapper: async () => {
            await admin(
                'POST',
                `/${REALM}/clients/${await clientUuid()}/protocol-mappers/models`,
                idTokenMapper('realm access', 'oidc-usermodel-realm-role-mapper', {
                    'claim.name': 'realm_access.roles',
                    multivalued: 'true',
                    'jsonType.label': 'String',
                }),
            );
        },
        stop: () => {
            docker(['rm', '-f', CONTAINER]);
        },
    };
}

export const keycloakSetup: IdpSetup<Keycloak> = {
    host: HOST,
    issuer: ISSUER,
    clientId: () => CLIENT_ID,
    start: startKeycloak,
};
