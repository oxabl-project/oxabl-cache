import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { useState } from 'react';
import { formatInstant } from './format';
import { type AccessPolicy, type CacheChoice, type Grant, type Issuer, type Panel, settingsPath } from './settings';
import { usePlace } from './organization';

/** The access policies of a place's settings page. */
function policiesPath(base: string): string {
    return `${settingsPath(base)}/access-policies`;
}

interface Props {
    policies: Panel<AccessPolicy[]>;
    issuers: Panel<Issuer[]>;
    caches: CacheChoice[];
}

/** Who may sign in through which claim, what they get, and the form that adds a policy. */
export default function AccessPoliciesPanel({ policies, issuers, caches }: Props) {
    const names = new Map(caches.map((cache) => [cache.id, cache.display_name]));

    return (
        <section aria-labelledby="access-policies" className="flex flex-col gap-4 border-t pt-6">
            <h2 id="access-policies">Access policies</h2>
            <p className="max-w-2xl">
                A policy says: people whose identity provider token holds this value in this claim may sign in and get
                these grants. A person who leaves the group loses the grants at their next sign-in.
            </p>
            <p className="notice">The server never returns a policy's value, so it is not shown here.</p>
            {policies.status === 'failed' ? (
                <p className="notice error" role="alert">
                    The access policies could not be read: {policies.message}
                </p>
            ) : (
                <PolicyList policies={policies.value} names={names} />
            )}
            <PolicyForm issuers={issuers.status === 'ready' ? issuers.value : []} caches={caches} />
        </section>
    );
}

function grantsText(grants: Grant[], names: ReadonlyMap<string, string>): string {
    return grants
        .map((grant) => {
            const name = grant.cache === null ? 'every cache' : (names.get(grant.cache) ?? grant.cache);
            return `${grant.scopes.join(', ')} on ${name}`;
        })
        .join('; ');
}

function PolicyList({ policies, names }: { policies: AccessPolicy[]; names: ReadonlyMap<string, string> }) {
    const { base } = usePlace();
    const [busy, setBusy] = useState(false);
    if (policies.length === 0) {
        return <p className="notice">No access policy is set. Nobody can sign in through a policy.</p>;
    }
    const remove = (name: string): void => {
        setBusy(true);
        router.delete(`${policiesPath(base)}/${encodeURIComponent(name)}`, { onFinish: () => setBusy(false) });
    };

    return (
        <div className="overflow-x-auto">
            <table className="caches">
                <caption className="sr-only">Access policies</caption>
                <thead>
                    <tr>
                        <th scope="col">Name</th>
                        <th scope="col">Issuer</th>
                        <th scope="col">Claim</th>
                        <th scope="col">Grants</th>
                        <th scope="col">Created</th>
                        <th scope="col">Remove</th>
                    </tr>
                </thead>
                <tbody>
                    {policies.map((policy) => (
                        <tr key={policy.name}>
                            <th scope="row">{policy.name}</th>
                            <td>
                                <code>{policy.issuer}</code>
                            </td>
                            <td>
                                <code>{policy.claim}</code>
                            </td>
                            <td>{grantsText(policy.grants, names)}</td>
                            <td>{formatInstant(policy.created_at)}</td>
                            <td>
                                <Button
                                    disabled={busy}
                                    aria-label={`Delete policy ${policy.name}`}
                                    onClick={() => remove(policy.name)}
                                >
                                    Delete
                                </Button>
                            </td>
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    );
}

interface Draft {
    name: string;
    issuer: string;
    claim: string;
    value: string;
    read: string[];
    writePersonal: string[];
}

function PolicyForm({ issuers, caches }: { issuers: Issuer[]; caches: CacheChoice[] }) {
    const { base } = usePlace();
    const [draft, setDraft] = useState<Draft>({
        name: '',
        issuer: issuers[0]?.issuer ?? '',
        claim: 'groups',
        value: '',
        read: [],
        writePersonal: [],
    });
    const [busy, setBusy] = useState(false);
    if (issuers.length === 0 || caches.length === 0) {
        return <p className="notice">To add a policy, the tenant needs a registered issuer and at least one cache.</p>;
    }
    const change = (next: Partial<Draft>): void => setDraft((current) => ({ ...current, ...next }));
    const toggle = (list: string[], cache: string, on: boolean): string[] =>
        on ? [...list.filter((item) => item !== cache), cache] : list.filter((item) => item !== cache);
    const save = (): void => {
        setBusy(true);
        router.post(
            policiesPath(base),
            {
                name: draft.name,
                issuer: draft.issuer,
                claim: draft.claim,
                value: draft.value,
                read: draft.read,
                write_personal: draft.writePersonal,
            },
            { onFinish: () => setBusy(false) },
        );
    };

    return (
        <div role="group" aria-labelledby="new-policy" className="flex max-w-2xl flex-col items-start gap-4">
            <h3 id="new-policy" className="text-body">
                Add a policy
            </h3>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Name</FieldLabel>
                <Input
                    value={draft.name}
                    onValueChange={(name) => change({ name })}
                    autoComplete="off"
                    maxLength={128}
                />
                <FieldDescription className="notice text-code">1 to 128 characters.</FieldDescription>
            </Field>
            <div className="flex w-full flex-col gap-1">
                <label htmlFor="policy-issuer" className="notice">
                    Issuer
                </label>
                <select
                    id="policy-issuer"
                    className="border-rule-strong bg-paper text-ink w-full border px-3 py-2"
                    value={draft.issuer}
                    onChange={(event) => change({ issuer: event.target.value })}
                >
                    {issuers.map((issuer) => (
                        <option key={issuer.issuer} value={issuer.issuer}>
                            {issuer.issuer}
                        </option>
                    ))}
                </select>
            </div>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Claim</FieldLabel>
                <Input
                    value={draft.claim}
                    onValueChange={(claim) => change({ claim })}
                    autoComplete="off"
                    maxLength={128}
                />
                <FieldDescription className="notice text-code">Usually groups.</FieldDescription>
            </Field>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Value</FieldLabel>
                <Input
                    value={draft.value}
                    onValueChange={(value) => change({ value })}
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={512}
                />
                <FieldDescription className="notice text-code">
                    The group the claim must hold, 1 to 512 bytes.
                </FieldDescription>
            </Field>
            <fieldset className="flex flex-col gap-2">
                <legend className="notice">Grants</legend>
                {caches.map((cache) => {
                    const read = draft.read.includes(cache.id);
                    return (
                        <div key={cache.id} className="flex flex-wrap gap-x-6">
                            <label className="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    checked={read}
                                    onChange={(event) =>
                                        change({
                                            read: toggle(draft.read, cache.id, event.target.checked),
                                            writePersonal: event.target.checked
                                                ? draft.writePersonal
                                                : toggle(draft.writePersonal, cache.id, false),
                                        })
                                    }
                                />
                                read on {cache.display_name}
                            </label>
                            <label className="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    disabled={!read}
                                    checked={draft.writePersonal.includes(cache.id)}
                                    onChange={(event) =>
                                        change({
                                            writePersonal: toggle(draft.writePersonal, cache.id, event.target.checked),
                                        })
                                    }
                                />
                                also write:personal on {cache.display_name}
                            </label>
                        </div>
                    );
                })}
            </fieldset>
            <Button data-variant="solid" disabled={busy} onClick={save}>
                Add policy
            </Button>
        </div>
    );
}
