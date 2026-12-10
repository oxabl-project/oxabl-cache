import { Form, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldError, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { type ReactNode, useState } from 'react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';
import CopyValue from '../parts/CopyValue';
import { useKeptFields } from '../parts/HeldWrite';
import Panel from '../parts/Panel';
import { beginWizardSignIn } from '../sign-in/flow';

interface Identity {
    name: string | null;
    email: string | null;
    subject: string;
}

interface PreviewClaim {
    name: string;
    values: string[];
    is_array: boolean;
}

/** The device and loopback flows' own client ids; `null` when the flow uses the client id. */
interface FlowIds {
    device: string | null;
    loopback: string | null;
}

type FlowState = 'active' | 'pending' | 'held';

interface FlowView {
    client_id: string;
    own: boolean;
    state: FlowState;
}

interface SignIn {
    issuer: string;
    client_id: string;
    device: FlowView;
    loopback: FlowView;
    login_table: string;
}

type Step =
    | { step: 'done'; tenant: string; sign_in: SignIn | null }
    | { step: 'not_configured' }
    | { step: 'pair' }
    | { step: 'test'; issuer: string; client_id: string; flows: FlowIds }
    | {
          step: 'preview';
          issuer: string;
          client_id: string;
          flows: FlowIds;
          identity: Identity;
          claims: { usable: PreviewClaim[]; nested: string[] };
          needs_claim: boolean;
          organization_claims: string[];
      };

interface Registration {
    redirect_uri: string;
    web_origin: string;
}

interface Props {
    organization: { id: string; name: string };
    registration: Registration;
    wizard: Step;
}

/** The loopback address `oxabl-cache join` listens on, on any port. */
const KEYCLOAK_LOOPBACK = 'http://127.0.0.1/*';
const LOOPBACK = 'http://127.0.0.1/callback';

type Provider = 'keycloak' | 'entra' | 'zitadel' | 'auth0' | 'okta' | 'google' | 'other';

const PROVIDERS: readonly { id: Provider; label: string }[] = [
    { id: 'keycloak', label: 'Keycloak' },
    { id: 'entra', label: 'Microsoft Entra ID' },
    { id: 'zitadel', label: 'Zitadel' },
    { id: 'auth0', label: 'Auth0' },
    { id: 'okta', label: 'Okta' },
    { id: 'google', label: 'Google (not supported yet)' },
    { id: 'other', label: 'Another OpenID Connect provider' },
];

/** The Zitadel Action that copies the user's role keys into a top-level `groups` claim. */
const ZITADEL_ACTION = `function groups(ctx, api) {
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

const FLOW_COMMAND: Record<keyof FlowIds, string> = {
    device: 'oxabl-cache login',
    loopback: 'oxabl-cache join',
};

const STATE_WORDS: Record<FlowState, string> = {
    active: 'accepted',
    pending: 'waits for your first sign-in with it',
    held: 'another tenant holds it',
};

/** The rows that name each flow's own client id, when it has one. */
function FlowRows({ flows }: { flows: FlowIds }) {
    return (
        <>
            {flows.device !== null && (
                <>
                    <dt className="notice">CLI sign-in client id (device)</dt>
                    <dd>
                        <code>{flows.device}</code>
                    </dd>
                </>
            )}
            {flows.loopback !== null && (
                <>
                    <dt className="notice">Join client id (loopback)</dt>
                    <dd>
                        <code>{flows.loopback}</code>
                    </dd>
                </>
            )}
        </>
    );
}

/**
 * The identity provider wizard of an organization without a tenant: what the registration at the
 * identity provider needs, the issuer and client id, a test sign-in, the identity it names, and
 * the tenant created with that sign-in as proof.
 */
export default function IdentityProvider({ organization, registration, wizard }: Props) {
    const base = `/orgs/${organization.id}`;

    return (
        <div className="flex max-w-3xl flex-col gap-8">
            <p className="notice">
                <a href={base}>{organization.name}</a> / identity provider
            </p>
            <h1>Identity provider</h1>
            <AccountNotices />
            {wizard.step === 'done' && <Done base={base} step={wizard} />}
            {wizard.step === 'not_configured' && (
                <p className="notice error" role="alert" data-state="not-configured">
                    The hosted service is not set up to create tenants yet (it has no operator token with the scopes
                    tenants:read and tenants:write), so this wizard cannot finish. Everything else in the organization
                    works as before.
                </p>
            )}
            {wizard.step === 'pair' && <PairStep base={base} registration={registration} />}
            {wizard.step === 'test' && <TestStep base={base} step={wizard} />}
            {wizard.step === 'preview' && <PreviewStep base={base} step={wizard} />}
        </div>
    );
}

function Done({ base, step }: { base: string; step: Extract<Step, { step: 'done' }> }) {
    const signIn = step.sign_in;
    const own = signIn === null ? [] : (['device', 'loopback'] as const).filter((flow) => signIn[flow].own);

    return (
        <>
            <Panel id="tenant" title="Sign-in">
                <div className="flex flex-col gap-3" data-state="done">
                    <p>
                        This organization's tenant is <code>{step.tenant}</code>. Its people sign in through this
                        identity provider:
                    </p>
                    {signIn === null ? (
                        <p className="notice error" role="alert">
                            The cache server could not say how its people sign in right now.
                        </p>
                    ) : (
                        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1" data-testid="sign-in">
                            <dt className="notice">Issuer</dt>
                            <dd>
                                <code>{signIn.issuer}</code>
                            </dd>
                            <dt className="notice">Client id</dt>
                            <dd>
                                <code>{signIn.client_id}</code>
                            </dd>
                            {own.map((flow) => (
                                <Setting
                                    key={flow}
                                    name={
                                        flow === 'device'
                                            ? 'CLI sign-in client id (device)'
                                            : 'Join client id (loopback)'
                                    }
                                >
                                    <code>{signIn[flow].client_id}</code>{' '}
                                    <span className="notice" data-flow={flow} data-flow-state={signIn[flow].state}>
                                        ({STATE_WORDS[signIn[flow].state]})
                                    </span>
                                </Setting>
                            ))}
                        </dl>
                    )}
                    {signIn !== null && own.some((flow) => signIn[flow].state === 'pending') && (
                        <p data-state="flows-pending">
                            {signIn.device.own && signIn.device.state === 'pending' && (
                                <>
                                    Run <code>{FLOW_COMMAND.device}</code> within 24 hours: your first sign-in proves
                                    the CLI client.{' '}
                                </>
                            )}
                            {signIn.loopback.own && signIn.loopback.state === 'pending' && (
                                <>
                                    <code>{FLOW_COMMAND.loopback}</code> proves the loopback client.
                                </>
                            )}{' '}
                            Only the sign-in of the person who named a client id proves it; after 24 hours, name it
                            again on the sign-in settings page.
                        </p>
                    )}
                    {signIn !== null && own.some((flow) => signIn[flow].state === 'held') && (
                        <p className="notice error" role="alert">
                            Another tenant holds a client id of this sign-in, so a token for it opens nothing. The
                            service's operators settle it; or register a client of your own and name it on the sign-in
                            settings page.
                        </p>
                    )}
                    <p>
                        A tenant admin changes it, and the access policies that let people in, on the{' '}
                        <a href={`${base}/settings/sign-in`}>sign-in settings</a> page.
                    </p>
                </div>
            </Panel>
            <Panel id="next" title="Next: your first cache">
                <div className="flex flex-col gap-3">
                    <p>
                        {/* A full page load: the caches' policy names the tenant's identity provider. */}
                        <a href={`${base}/caches`}>Create the first cache</a> on the caches page. You become its first
                        owner in this browser, and its page then guides you, step by step, to people and CI using it.
                    </p>
                    <p>
                        Each cache's page has its <code>.oxabl/cache.toml</code> panel: commit that file in the
                        repository. <code>oxabl-cache approve</code> refuses to run until its <code>[login]</code> table
                        names these client ids:
                    </p>
                    {signIn !== null && (
                        <>
                            <pre tabIndex={0} className="overflow-x-auto" data-testid="login-table">
                                <code>{signIn.login_table}</code>
                            </pre>
                            <CopyValue label="the [login] table" value={signIn.login_table} shown={false} />
                        </>
                    )}
                </div>
            </Panel>
        </>
    );
}

function Setting({ name, children }: { name: string; children: ReactNode }) {
    return (
        <>
            <dt className="notice">{name}</dt>
            <dd>{children}</dd>
        </>
    );
}

function KeycloakSettings({ registration }: { registration: Registration }) {
    return (
        <div className="flex flex-col gap-3" data-provider="keycloak">
            <p>
                In your realm, create a client of type OpenID Connect. Its client ID is the one you enter below. Under
                its settings:
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Client authentication">Off (a public client, no secret)</Setting>
                <Setting name="Standard flow">On</Setting>
                <Setting name="OAuth 2.0 Device Authorization Grant">On</Setting>
                <Setting name="Direct access grants, implicit flow, service account roles">Off</Setting>
                <Setting name="PKCE method">S256 (require PKCE: On)</Setting>
                <Setting name="Valid redirect URIs">
                    <span className="flex flex-col gap-2">
                        <CopyValue label="the redirect URI" value={registration.redirect_uri} />
                        <CopyValue label="the loopback redirect URI" value={KEYCLOAK_LOOPBACK} />
                    </span>
                </Setting>
                <Setting name="Web origins">
                    <CopyValue label="the web origin" value={registration.web_origin} />
                </Setting>
            </dl>
            <p>
                For access policies, add a claim: Client scopes, then <code>&lt;client&gt;-dedicated</code>, then Add
                mapper, Group Membership, with token claim name <code>groups</code>, full group path On, and add to ID
                token On. Policies then name <code>groups=/&lt;group&gt;</code>.
            </p>
            <p>
                The issuer is <code>https://&lt;host&gt;/realms/&lt;realm&gt;</code>, on port 443, with no port in the
                address.
            </p>
        </div>
    );
}

function EntraSettings({ registration }: { registration: Registration }) {
    return (
        <div className="flex flex-col gap-3" data-provider="entra">
            <p>
                In App registrations, register an application. Its Application (client) ID is the client id you enter
                below. Under Authentication:
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Add a platform: Single-page application">
                    <CopyValue label="the redirect URI" value={registration.redirect_uri} />
                </Setting>
                <Setting name="Add a platform: Mobile and desktop applications">
                    <span className="flex flex-col gap-2">
                        <CopyValue label="the loopback redirect URI" value={LOOPBACK} />
                        <span className="notice">
                            The portal refuses an http address: add it in the Manifest, under replyUrlsWithType.
                        </span>
                    </span>
                </Setting>
                <Setting name="Allow public client flows">Yes (no client secret)</Setting>
            </dl>
            <p>
                The single-page application platform lets the browser at <code>{registration.web_origin}</code> call the
                token endpoint. For access policies, create app roles and assign people to them; policies then name{' '}
                <code>roles=&lt;role value&gt;</code>. Do not use <code>groups</code>: it holds object ids and stops
                above 200 groups.
            </p>
            <p>
                The issuer is <code>https://login.microsoftonline.com/&lt;Directory (tenant) ID&gt;/v2.0</code>. The{' '}
                <code>common</code> and <code>organizations</code> addresses name no directory and are refused. Entra ID
                is expected to work with one registration; it is not yet verified against a live directory.
            </p>
        </div>
    );
}

function OtherSettings({ registration }: { registration: Registration }) {
    return (
        <div className="flex flex-col gap-3" data-provider="other">
            <p>
                One public client (no secret) serves the browser sign-in, <code>oxabl-cache login</code> and{' '}
                <code>oxabl-cache join</code>. When your provider allows the device grant or the loopback redirect only
                on another kind of client, register that client too and name it in step 2.
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Authorization code with PKCE (S256)">
                    <CopyValue label="the redirect URI" value={registration.redirect_uri} />
                </Setting>
                <Setting name="Allowed web origin (CORS) for the token endpoint">
                    <CopyValue label="the web origin" value={registration.web_origin} />
                </Setting>
                <Setting name="Device authorization grant">On</Setting>
                <Setting name="Loopback redirect, any port">
                    <CopyValue label="the loopback redirect URI" value={LOOPBACK} />
                </Setting>
            </dl>
            <p>
                The issuer is the exact <code>iss</code> of its tokens, https on port 443 with no port in the address.
                Keep a trailing slash when the provider's issuer has one, as Auth0's does.
            </p>
        </div>
    );
}

function ZitadelSettings({ registration }: { registration: Registration }) {
    return (
        <div className="flex flex-col gap-3" data-provider="zitadel">
            <p>
                In your project, create one application of type Native. Its client ID is the one you enter below. It
                serves the browser sign-in, <code>oxabl-cache login</code> and <code>oxabl-cache join</code>:
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Grant types">Authorization Code and Device Code</Setting>
                <Setting name="Authentication method">None (PKCE)</Setting>
                <Setting name="Redirect URIs">
                    <span className="flex flex-col gap-2">
                        <CopyValue label="the redirect URI" value={registration.redirect_uri} />
                        <CopyValue label="the loopback redirect URI" value={LOOPBACK} />
                    </span>
                </Setting>
                <Setting name="Development mode">
                    Off (Zitadel takes the loopback address on any port without it)
                </Setting>
                <Setting name="Additional origins">None (Zitadel answers the browser at any origin)</Setting>
                <Setting name="Project: Assert roles on authentication">On</Setting>
            </dl>
            <p>
                For access policies, add an Action named <code>groups</code> with this code, and add it to the flow
                Complement Token, trigger Pre Userinfo creation. It copies the user's role keys into a top-level{' '}
                <code>groups</code> claim; policies then name <code>groups=&lt;role key&gt;</code>, with no leading
                slash. Zitadel's own roles claim is an object, which a policy cannot match.
            </p>
            <pre tabIndex={0} className="overflow-x-auto">
                <code>{ZITADEL_ACTION}</code>
            </pre>
            <CopyValue label="the Action's code" value={ZITADEL_ACTION} shown={false} />
            <p>
                The issuer is the instance's address, such as <code>https://&lt;instance&gt;.zitadel.cloud</code>, with
                no trailing slash.
            </p>
        </div>
    );
}

function Auth0Settings({ registration }: { registration: Registration }) {
    return (
        <div className="flex flex-col gap-3" data-provider="auth0">
            <p>
                Auth0 allows the device grant only on a Native application, so this service uses two applications. A
                Single-Page Application serves the browser sign-in:
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Allowed Callback URLs">
                    <CopyValue label="the redirect URI" value={registration.redirect_uri} />
                </Setting>
                <Setting name="Allowed Web Origins and Allowed Origins (CORS)">
                    <CopyValue label="the web origin" value={registration.web_origin} />
                </Setting>
            </dl>
            <p>
                A Native application serves <code>oxabl-cache login</code> and <code>oxabl-cache join</code>:
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Grant Types">Authorization Code and Device Code</Setting>
                <Setting name="Token Endpoint Authentication Method">None</Setting>
                <Setting name="Allowed Callback URLs">
                    <CopyValue label="the loopback redirect URI" value={LOOPBACK} />
                </Setting>
            </dl>
            <p>
                The issuer is <code>https://&lt;tenant&gt;.&lt;region&gt;.auth0.com/</code>, with its trailing slash.
                For access policies, add a top-level claim to the ID token with a Login Action (
                <code>api.idToken.setCustomClaim</code>). Auth0 with two applications is not yet verified against a live
                tenant; whether it ignores the port of the loopback callback is not confirmed.
            </p>
        </div>
    );
}

function OktaSettings({ registration }: { registration: Registration }) {
    return (
        <div className="flex flex-col gap-3" data-provider="okta">
            <p>An OIDC app integration of type Single-Page Application serves the browser sign-in:</p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Grant type">Authorization Code (PKCE)</Setting>
                <Setting name="Sign-in redirect URIs">
                    <CopyValue label="the redirect URI" value={registration.redirect_uri} />
                </Setting>
                <Setting name="Trusted Origins (CORS)">
                    <CopyValue label="the web origin" value={registration.web_origin} />
                </Setting>
            </dl>
            <p>
                A Native app integration serves <code>oxabl-cache login</code> and <code>oxabl-cache join</code>. Okta's
                documents disagree on whether a single-page app may also have the device grant: when your Okta offers it
                there, add the grant and the loopback redirect to the single-page app and use it for the CLI too.
            </p>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
                <Setting name="Grant types">Authorization Code and Device Authorization</Setting>
                <Setting name="Client authentication">None (PKCE)</Setting>
                <Setting name="Sign-in redirect URIs">
                    <CopyValue label="the loopback redirect URI" value={LOOPBACK} />
                </Setting>
            </dl>
            <p>
                The issuer is your authorization server's, such as{' '}
                <code>https://&lt;org&gt;.okta.com/oauth2/default</code>. For access policies, add a groups claim to the
                ID token on that authorization server. Okta is not yet verified against a live organization.
            </p>
        </div>
    );
}

function GoogleSettings() {
    return (
        <div className="flex flex-col gap-3" data-provider="google">
            <p className="notice error" role="alert" data-state="google-unsupported">
                Google is not supported yet. Its documents do not confirm that a browser may trade a Web application
                client's code without its confidential secret, or that its token endpoint answers a browser.
            </p>
            <p>
                When it is, Google will need three clients: a Web application client (the browser sign-in), a TVs and
                Limited Input devices client (<code>oxabl-cache login</code>, with its secret) and a Desktop app client
                (<code>oxabl-cache join</code>), with the required claim <code>hd</code> for your organization. Google
                documents that an installed app cannot keep its secret confidential; the cache server would give it to
                anyone who reads your tenant's sign-in settings.
            </p>
        </div>
    );
}

/** Which own client ids the pair form asks for, from the provider the owner picked. */
type FlowFields = 'none' | 'native' | 'separate';

function flowFieldsOf(provider: Provider, okSpaHasDevice: boolean, otherNeedsMore: boolean): FlowFields {
    switch (provider) {
        case 'auth0':
            return 'native';
        case 'okta':
            return okSpaHasDevice ? 'none' : 'native';
        case 'other':
            return otherNeedsMore ? 'separate' : 'none';
        default:
            return 'none';
    }
}

/**
 * One client id that serves both `oxabl-cache login` and `oxabl-cache join`, posted as each
 * flow's own id.
 */
function NativeClientField({ label, error }: { label: string; error: string | undefined }) {
    const [value, setValue] = useState('');

    return (
        <Field invalid={error === undefined ? undefined : true} className="flex w-full flex-col gap-1">
            <FieldLabel>{label}</FieldLabel>
            <Input
                value={value}
                onValueChange={(text) => setValue(text)}
                autoComplete="off"
                spellCheck={false}
                maxLength={255}
                required
            />
            <input type="hidden" name="device_client_id" value={value} />
            <input type="hidden" name="loopback_client_id" value={value} />
            <FieldDescription className="notice text-code">
                The client id oxabl-cache login and oxabl-cache join use.
            </FieldDescription>
            {error === undefined ? (
                <FieldError className="notice error" />
            ) : (
                <FieldError className="notice error" match>
                    {error}
                </FieldError>
            )}
        </Field>
    );
}

function PairStep({ base, registration }: { base: string; registration: Registration }) {
    const [provider, setProvider] = useState<Provider>('keycloak');
    const [oktaSpaHasDevice, setOktaSpaHasDevice] = useState(false);
    const [otherNeedsMore, setOtherNeedsMore] = useState(false);
    const fields = flowFieldsOf(provider, oktaSpaHasDevice, otherNeedsMore);
    const browserLabel =
        provider === 'auth0'
            ? 'Single-Page Application client id'
            : provider === 'okta'
              ? 'Single-page app client id'
              : 'Client id';

    return (
        <>
            <Panel id="registration" title="1. Register the service at your identity provider">
                <div className="flex flex-col gap-4">
                    <div className="flex flex-col gap-1">
                        <label htmlFor="idp-kind" className="notice">
                            Identity provider
                        </label>
                        <select
                            id="idp-kind"
                            className="border-rule-strong bg-paper text-ink w-full border px-3 py-2"
                            value={provider}
                            onChange={(event) => setProvider(event.target.value as Provider)}
                        >
                            {PROVIDERS.map((item) => (
                                <option key={item.id} value={item.id}>
                                    {item.label}
                                </option>
                            ))}
                        </select>
                    </div>
                    {provider === 'keycloak' && <KeycloakSettings registration={registration} />}
                    {provider === 'entra' && <EntraSettings registration={registration} />}
                    {provider === 'zitadel' && <ZitadelSettings registration={registration} />}
                    {provider === 'auth0' && <Auth0Settings registration={registration} />}
                    {provider === 'okta' && <OktaSettings registration={registration} />}
                    {provider === 'google' && <GoogleSettings />}
                    {provider === 'other' && <OtherSettings registration={registration} />}
                    <p className="notice">
                        Access policies match a top-level claim of the ID token: a text or a list of texts. A nested
                        claim, such as Keycloak's <code>realm_access.roles</code>, cannot be used.
                    </p>
                </div>
            </Panel>
            {provider !== 'google' && (
                <Panel id="pair" title="2. Name the issuer and the client ids">
                    <Form
                        key={`${provider}-${fields}`}
                        action={`${base}/identity-provider/pair`}
                        method="post"
                        className="flex flex-col items-start gap-4"
                    >
                        {({ errors, processing }) => (
                            <>
                                <TextField
                                    name="issuer"
                                    label="Issuer"
                                    autoComplete="off"
                                    description="https, port 443, no port, query or fragment; exactly as the tokens name it."
                                    error={errors['issuer']}
                                />
                                <TextField
                                    name="client_id"
                                    label={browserLabel}
                                    autoComplete="off"
                                    description="The client id of the registration the browser signs in with, with no secret."
                                    error={errors['client_id']}
                                />
                                {provider === 'okta' && (
                                    <label className="flex items-center gap-2">
                                        <input
                                            type="checkbox"
                                            checked={oktaSpaHasDevice}
                                            onChange={(event) => setOktaSpaHasDevice(event.target.checked)}
                                        />
                                        My single-page app has the device grant and the loopback redirect: use it for
                                        the CLI too
                                    </label>
                                )}
                                {provider === 'other' && (
                                    <label className="flex items-center gap-2">
                                        <input
                                            type="checkbox"
                                            checked={otherNeedsMore}
                                            onChange={(event) => setOtherNeedsMore(event.target.checked)}
                                        />
                                        My provider needs another client for the CLI
                                    </label>
                                )}
                                {fields === 'native' && (
                                    <NativeClientField
                                        label={
                                            provider === 'auth0'
                                                ? 'Native application client id'
                                                : 'Native app client id'
                                        }
                                        error={errors['device_client_id'] ?? errors['loopback_client_id']}
                                    />
                                )}
                                {fields === 'separate' && (
                                    <>
                                        <TextField
                                            name="device_client_id"
                                            label="Client id for oxabl-cache login (device grant)"
                                            autoComplete="off"
                                            required={false}
                                            description="Leave it empty when the client above has the device grant."
                                            error={errors['device_client_id']}
                                        />
                                        <TextField
                                            name="loopback_client_id"
                                            label="Client id for oxabl-cache join (loopback redirect)"
                                            autoComplete="off"
                                            required={false}
                                            description="Leave it empty when the client above has the loopback redirect."
                                            error={errors['loopback_client_id']}
                                        />
                                    </>
                                )}
                                <SubmitButton busy={processing}>Continue to the test sign-in</SubmitButton>
                            </>
                        )}
                    </Form>
                </Panel>
            )}
        </>
    );
}

function StartAgain({ base, label }: { base: string; label: string }) {
    const [busy, setBusy] = useState(false);
    return (
        <Button
            disabled={busy}
            onClick={() => {
                setBusy(true);
                router.delete(`${base}/identity-provider`, { onFinish: () => setBusy(false) });
            }}
        >
            {label}
        </Button>
    );
}

function TestStep({ base, step }: { base: string; step: Extract<Step, { step: 'test' }> }) {
    const [failure, setFailure] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);
    const test = async (): Promise<void> => {
        setBusy(true);
        setFailure(null);
        const started = await beginWizardSignIn(
            step.issuer,
            { origin: window.location.origin, storage: window.sessionStorage },
            base,
        );
        if (started.ok) {
            window.location.assign(started.value);
            return;
        }
        setBusy(false);
        setFailure(started.error.message);
    };

    return (
        <Panel id="test" title="3. Test sign-in">
            <div className="flex flex-col items-start gap-4" data-state="test">
                <p>
                    Sign in once with this pair. The identity provider asks you to sign in again; its token proves that
                    the registration works and names the tenant's first administrator: you.
                </p>
                <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1">
                    <dt className="notice">Issuer</dt>
                    <dd>
                        <code>{step.issuer}</code>
                    </dd>
                    <dt className="notice">Client id</dt>
                    <dd>
                        <code>{step.client_id}</code>
                    </dd>
                    <FlowRows flows={step.flows} />
                </dl>
                {failure !== null && (
                    <p className="notice error" role="alert">
                        {failure}
                    </p>
                )}
                <div className="flex flex-wrap gap-4">
                    <Button data-variant="solid" disabled={busy} onClick={() => void test()}>
                        Sign in with the identity provider
                    </Button>
                    <StartAgain base={base} label="Use another issuer or client id" />
                </div>
            </div>
        </Panel>
    );
}

/**
 * The secrets of the flows' own clients, typed now and sent once with the tenant: never kept in the
 * session, never shown again. One field serves both flows when they share a client.
 */
function SecretFields({
    flows,
    secrets,
    setSecrets,
}: {
    flows: FlowIds;
    secrets: FlowSecrets;
    setSecrets: (secrets: FlowSecrets) => void;
}) {
    const shared = flows.device !== null && flows.device === flows.loopback;
    const fields: { key: keyof FlowIds; id: string; label: string }[] = [];
    if (shared && flows.device !== null) {
        fields.push({ key: 'device', id: flows.device, label: 'Client secret of the CLI client' });
    } else {
        if (flows.device !== null) {
            fields.push({ key: 'device', id: flows.device, label: 'Client secret of the CLI sign-in client' });
        }
        if (flows.loopback !== null) {
            fields.push({ key: 'loopback', id: flows.loopback, label: 'Client secret of the join client' });
        }
    }
    if (fields.length === 0) {
        return null;
    }

    return (
        <div className="flex w-full flex-col gap-3" data-state="flow-secrets">
            <p className="notice">
                Leave these empty for a public client. Type a secret only when your provider documents it as not
                confidential, as Google does for an installed app's client: the cache server gives it to anyone who
                reads your tenant's sign-in settings. Never type a web application client's secret. The secret goes to
                the cache server once, with the tenant; if the tenant is not created, type it again.
            </p>
            {fields.map((field) => (
                <Field key={field.key} className="flex w-full flex-col gap-1">
                    <FieldLabel>
                        {field.label} (<code>{field.id}</code>), optional
                    </FieldLabel>
                    <Input
                        type="password"
                        value={secrets[field.key]}
                        onValueChange={(value) =>
                            setSecrets(shared ? { device: value, loopback: value } : { ...secrets, [field.key]: value })
                        }
                        autoComplete="off"
                        spellCheck={false}
                        maxLength={256}
                    />
                </Field>
            ))}
        </div>
    );
}

type FlowSecrets = Record<keyof FlowIds, string>;

/** The confirmation's body: the claim when the issuer needs one, and each secret typed. */
function confirmation(step: Extract<Step, { step: 'preview' }>, claim: string, secrets: FlowSecrets) {
    const body: Record<string, string> = {};
    if (step.needs_claim) {
        body['required_claim'] = claim;
    }
    if (step.flows.device !== null && secrets.device !== '') {
        body['device_client_secret'] = secrets.device;
    }
    if (step.flows.loopback !== null && secrets.loopback !== '') {
        body['loopback_client_secret'] = secrets.loopback;
    }
    return body;
}

function PreviewStep({ base, step }: { base: string; step: Extract<Step, { step: 'preview' }> }) {
    const kept = useKeptFields(`${base}/identity-provider/tenant`);
    const keptClaim = kept?.['required_claim'];
    const [claim, setClaim] = useState(
        typeof keptClaim === 'string' && step.organization_claims.includes(keptClaim)
            ? keptClaim
            : (step.organization_claims[0] ?? ''),
    );
    const [secrets, setSecrets] = useState<FlowSecrets>({ device: '', loopback: '' });
    const [busy, setBusy] = useState(false);
    const create = (): void => {
        setBusy(true);
        router.post(`${base}/identity-provider/tenant`, confirmation(step, claim, secrets), {
            onFinish: () => {
                setBusy(false);
                setSecrets({ device: '', loopback: '' });
            },
        });
    };

    return (
        <Panel id="preview" title="4. Check and confirm">
            <div className="flex flex-col items-start gap-4" data-state="preview">
                <p>
                    The identity provider signed in this person. This page shows what the token says; the cache server
                    checks its signature when you confirm, and makes this person the tenant's first administrator.
                </p>
                <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1" data-testid="identity">
                    <dt className="notice">Name</dt>
                    <dd>{step.identity.name ?? 'not given'}</dd>
                    <dt className="notice">Email</dt>
                    <dd>{step.identity.email ?? 'not given'}</dd>
                    <dt className="notice">Subject</dt>
                    <dd>
                        <code>{step.identity.subject}</code>
                    </dd>
                    <dt className="notice">Issuer</dt>
                    <dd>
                        <code>{step.issuer}</code>
                    </dd>
                    <dt className="notice">Client id</dt>
                    <dd>
                        <code>{step.client_id}</code>
                    </dd>
                    <FlowRows flows={step.flows} />
                </dl>
                <h2>Claims for access policies</h2>
                {step.claims.usable.length === 0 ? (
                    <p className="notice">The token has no top-level claim that a policy could match.</p>
                ) : (
                    <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1" data-testid="policy-claims">
                        {step.claims.usable.map((item) => (
                            <Setting key={item.name} name={item.name}>
                                <code>{item.is_array ? item.values.join(', ') : item.values[0]}</code>
                            </Setting>
                        ))}
                    </dl>
                )}
                <p className="notice">
                    Only top-level texts and lists of texts can serve a policy.
                    {step.claims.nested.length > 0 &&
                        ` Nested claims cannot be used: ${step.claims.nested.join(', ')} (such as Keycloak's realm_access.roles).`}
                </p>
                {step.needs_claim && (
                    <div className="flex w-full flex-col gap-1">
                        <label htmlFor="required-claim" className="notice">
                            The claim that names your organization
                        </label>
                        <select
                            id="required-claim"
                            className="border-rule-strong bg-paper text-ink w-full border px-3 py-2"
                            value={claim}
                            onChange={(event) => setClaim(event.target.value)}
                        >
                            {step.organization_claims.map((name) => (
                                <option key={name} value={name}>
                                    {name}
                                </option>
                            ))}
                        </select>
                        <p className="notice">
                            This issuer signs in people of many organizations. Every token must then carry this claim
                            with the value in this token.
                        </p>
                    </div>
                )}
                <SecretFields flows={step.flows} secrets={secrets} setSecrets={setSecrets} />
                {(step.flows.device !== null || step.flows.loopback !== null) && (
                    <p>
                        The tenant waits for your first <code>oxabl-cache login</code> and <code>oxabl-cache join</code>{' '}
                        with the CLI's client ids, within 24 hours: only a sign-in of yours proves them.
                    </p>
                )}
                <div className="flex flex-wrap gap-4">
                    <Button data-variant="solid" disabled={busy || (step.needs_claim && claim === '')} onClick={create}>
                        Create the tenant
                    </Button>
                    <StartAgain base={base} label="Start again" />
                </div>
            </div>
        </Panel>
    );
}
