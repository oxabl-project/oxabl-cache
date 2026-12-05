import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { useState } from 'react';
import { formatInstant } from './format';
import { usePlace } from './organization';
import { type Flow, type SignInClient, type SignInPair, settingsPath } from './settings';

const FLOWS: readonly { flow: Flow; title: string; command: string }[] = [
    { flow: 'device', title: 'CLI sign-in client (device grant)', command: 'oxabl-cache login' },
    { flow: 'loopback', title: 'Join client (loopback redirect)', command: 'oxabl-cache join' },
];

function stateText(client: SignInClient, command: string): string {
    switch (client.state) {
        case 'active':
            return 'accepted';
        case 'pending':
            return client.pending_until === null
                ? `waits for your first ${command} with it`
                : `waits for your first ${command} with it, until ${formatInstant(client.pending_until)}`;
        case 'held':
            return 'another tenant holds it: a token for it opens nothing';
    }
}

/**
 * The device and loopback flows' clients: each flow's client id, whether the server accepts it,
 * whether it has a secret, and the form that names or clears a flow's own id. The browser cannot
 * prove these ids, so a new one waits for the admin's first sign-in with it.
 */
export default function FlowClientsPanel({ pair }: { pair: SignInPair }) {
    if (pair.clients === null) {
        return (
            <section aria-labelledby="flow-clients" className="flex flex-col gap-4 border-t pt-6">
                <h2 id="flow-clients">Clients of the CLI</h2>
                <p className="notice">
                    The cache server is older than flow client ids: <code>oxabl-cache login</code> and{' '}
                    <code>oxabl-cache join</code> use the client id above.
                </p>
            </section>
        );
    }
    const clients = pair.clients;

    return (
        <section aria-labelledby="flow-clients" className="flex flex-col gap-4 border-t pt-6">
            <h2 id="flow-clients">Clients of the CLI</h2>
            <p>
                Some identity providers allow the device grant (<code>oxabl-cache login</code>) or the loopback redirect
                (<code>oxabl-cache join</code>) only on another kind of client. Name that client here. The browser
                cannot prove it, so a new id is pending: your first <code>oxabl-cache login</code> (device) or{' '}
                <code>oxabl-cache join</code> (loopback) within 24 hours proves it, and only a sign-in of yours does. To
                prove it at once, run{' '}
                <code>oxabl-cache tenant sign-in client set --flow device|loopback --client-id &lt;id&gt;</code>.
            </p>
            {FLOWS.map(({ flow, title, command }) => (
                <FlowClient
                    key={flow}
                    flow={flow}
                    title={title}
                    command={command}
                    client={clients[flow]}
                    own={clients[flow].client_id !== pair.client_id}
                />
            ))}
        </section>
    );
}

interface FlowClientProps {
    flow: Flow;
    title: string;
    command: string;
    client: SignInClient;
    own: boolean;
}

function FlowClient({ flow, title, command, client, own }: FlowClientProps) {
    const { base } = usePlace();
    const path = `${settingsPath(base)}/clients/${flow}`;
    const [clientId, setClientId] = useState(own ? client.client_id : '');
    const [secret, setSecret] = useState('');
    const [removeSecret, setRemoveSecret] = useState(false);
    const [busy, setBusy] = useState(false);
    const save = (): void => {
        setBusy(true);
        const body: Record<string, string | boolean> = { client_id: clientId.trim() };
        if (secret !== '') {
            body['client_secret'] = secret;
        }
        if (removeSecret) {
            body['remove_secret'] = true;
        }
        router.put(path, body, {
            onFinish: () => {
                setBusy(false);
                setSecret('');
            },
        });
    };
    const clear = (): void => {
        setBusy(true);
        router.delete(path, { onFinish: () => setBusy(false) });
    };

    return (
        <div role="group" aria-labelledby={`flow-${flow}`} className="flex max-w-2xl flex-col items-start gap-3">
            <h3 id={`flow-${flow}`} className="text-body">
                {title}
            </h3>
            <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1" data-flow={flow}>
                <dt className="notice">Client id</dt>
                <dd>{own ? <code>{client.client_id}</code> : 'the sign-in client id above'}</dd>
                <dt className="notice">State</dt>
                <dd data-flow-state={client.state}>{stateText(client, command)}</dd>
                <dt className="notice">Secret</dt>
                <dd>{client.secret_set ? 'set (never shown)' : 'none'}</dd>
            </dl>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Id of the {flow} client</FieldLabel>
                <Input
                    value={clientId}
                    onValueChange={(value) => setClientId(value)}
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={256}
                />
            </Field>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Client secret, optional</FieldLabel>
                <Input
                    type="password"
                    value={secret}
                    onValueChange={(value) => setSecret(value)}
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={256}
                />
                <FieldDescription className="notice text-code">
                    Only an installed-app client's secret that your provider documents as not confidential: the cache
                    server gives it to anyone who reads this tenant's sign-in settings. Empty keeps the stored secret of
                    the same client id.
                </FieldDescription>
            </Field>
            {client.secret_set && (
                <label className="flex items-center gap-2">
                    <input
                        type="checkbox"
                        checked={removeSecret}
                        onChange={(event) => setRemoveSecret(event.target.checked)}
                    />
                    Remove the stored secret
                </label>
            )}
            <div className="flex flex-wrap gap-4">
                <Button data-variant="solid" disabled={busy || clientId.trim() === ''} onClick={save}>
                    Save the {flow} client
                </Button>
                {own && (
                    <Button disabled={busy} onClick={clear}>
                        Use the sign-in client id
                    </Button>
                )}
            </div>
        </div>
    );
}
