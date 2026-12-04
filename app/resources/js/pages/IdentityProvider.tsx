import { Form, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { type ReactNode, useState } from 'react';
import { AccountNotices, SubmitButton, TextField } from '../parts/AccountForm';
import CopyValue from '../parts/CopyValue';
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

type Step =
    | { step: 'done'; tenant: string; sign_in: { issuer: string; client_id: string } | null }
    | { step: 'not_configured' }
    | { step: 'pair' }
    | { step: 'test'; issuer: string; client_id: string }
    | {
          step: 'preview';
          issuer: string;
          client_id: string;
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
const ENTRA_LOOPBACK = 'http://127.0.0.1/callback';

type Provider = 'keycloak' | 'entra' | 'other' | 'unsupported';

const PROVIDERS: readonly { id: Provider; label: string }[] = [
    { id: 'keycloak', label: 'Keycloak' },
    { id: 'entra', label: 'Microsoft Entra ID' },
    { id: 'other', label: 'Another OpenID Connect provider' },
    { id: 'unsupported', label: 'Okta, Auth0 or Google' },
];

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
    const login =
        step.sign_in === null
            ? null
            : `[login]\nissuer = ${JSON.stringify(step.sign_in.issuer)}\nclient_id = ${JSON.stringify(step.sign_in.client_id)}\n`;

    return (
        <>
            <Panel id="tenant" title="Sign-in">
                <div className="flex flex-col gap-3" data-state="done">
                    <p>
                        This organization's tenant is <code>{step.tenant}</code>. Its people sign in through this
                        identity provider:
                    </p>
                    {step.sign_in === null ? (
                        <p className="notice error" role="alert">
                            The cache server could not say how its people sign in right now.
                        </p>
                    ) : (
                        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1">
                            <dt className="notice">Issuer</dt>
                            <dd>
                                <code>{step.sign_in.issuer}</code>
                            </dd>
                            <dt className="notice">Client id</dt>
                            <dd>
                                <code>{step.sign_in.client_id}</code>
                            </dd>
                        </dl>
                    )}
                    <p>
                        A tenant admin changes it, and the access policies that let people in, on the{' '}
                        <a href={`${base}/settings/sign-in`}>sign-in settings</a> page.
                    </p>
                </div>
            </Panel>
            <Panel id="next" title="Next">
                <div className="flex flex-col gap-3">
                    <p>
                        Open the <a href={`${base}/caches`}>caches</a>. Each cache's page has its{' '}
                        <code>.oxabl/cache.toml</code> panel: commit that file in the repository.{' '}
                        <code>oxabl-cache approve</code> refuses to run until its <code>[login]</code> table names this
                        client id:
                    </p>
                    {login !== null && (
                        <>
                            <pre tabIndex={0} className="overflow-x-auto">
                                <code>{login}</code>
                            </pre>
                            <CopyValue label="the [login] table" value={login} shown={false} />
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
                        <CopyValue label="the loopback redirect URI" value={ENTRA_LOOPBACK} />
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
                One public client (no secret) must serve the browser sign-in, <code>oxabl-cache login</code> and{' '}
                <code>oxabl-cache join</code>:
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
                    <CopyValue label="the loopback redirect URI" value={ENTRA_LOOPBACK} />
                </Setting>
            </dl>
            <p>
                The issuer is the exact <code>iss</code> of its tokens, https on port 443 with no port in the address.
                Keep a trailing slash when the provider's issuer has one, as Auth0's does.
            </p>
        </div>
    );
}

function Unsupported() {
    return (
        <ul className="flex list-disc flex-col gap-2 pl-6" data-provider="unsupported">
            <li>
                Okta: not supported yet. Its documents disagree on whether one application can do the device grant and
                the browser sign-in, and nobody has checked it.
            </li>
            <li>
                Auth0: not supported yet. It needs two applications (the device grant only on a native one), and this
                service takes one client id.
            </li>
            <li>
                Google: not supported yet. It needs three client types and a client secret for the device grant, and
                this service takes one public client id.
            </li>
        </ul>
    );
}

function PairStep({ base, registration }: { base: string; registration: Registration }) {
    const [provider, setProvider] = useState<Provider>('keycloak');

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
                    {provider === 'other' && <OtherSettings registration={registration} />}
                    {provider === 'unsupported' && <Unsupported />}
                    <p className="notice">
                        Access policies match a top-level claim of the ID token: a text or a list of texts. A nested
                        claim, such as Keycloak's <code>realm_access.roles</code>, cannot be used.
                    </p>
                </div>
            </Panel>
            <Panel id="pair" title="2. Name the issuer and the client id">
                <Form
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
                                label="Client id"
                                autoComplete="off"
                                description="The client id of the registration, with no secret."
                                error={errors['client_id']}
                            />
                            <SubmitButton busy={processing}>Continue to the test sign-in</SubmitButton>
                        </>
                    )}
                </Form>
            </Panel>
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

function PreviewStep({ base, step }: { base: string; step: Extract<Step, { step: 'preview' }> }) {
    const [claim, setClaim] = useState(step.organization_claims[0] ?? '');
    const [busy, setBusy] = useState(false);
    const create = (): void => {
        setBusy(true);
        router.post(`${base}/identity-provider/tenant`, step.needs_claim ? { required_claim: claim } : {}, {
            onFinish: () => setBusy(false),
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
