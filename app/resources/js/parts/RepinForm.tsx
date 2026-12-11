import { Button } from '@ui-sdk/react/button';
import { Field, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { Textarea } from '@ui-sdk/react/textarea';
import { type ChangeEvent, useEffect, useState } from 'react';
import { CACHE_TOML_BYTES_MAX } from '../owner/limits';
import type { RepoPins, SignInPair, VaultFacts } from '../owner/messages';
import type { Result } from '../sign-in/result';

interface Props {
    facts: VaultFacts;
    /** The tenant's current pair, for the warning only: the form never shows it. */
    tenantPair: SignInPair;
    repin: (pair: SignInPair) => Promise<string | null>;
    /** Reads a `cache.toml` with the client's own parser, in the owner worker. */
    readCacheToml: (text: string) => Promise<Result<RepoPins, string>>;
}

type Candidate = { pair: SignInPair } | { problem: string } | null;

/** What the worker said of the text it was given; the form uses it only while the text is unchanged. */
interface Read {
    readonly text: string;
    readonly result: Result<RepoPins, string>;
}

function withoutSlash(address: string): string {
    return address.endsWith('/') ? address.slice(0, -1) : address;
}

/**
 * The pair to pin: from a pasted or dropped `cache.toml` when there is one (its loopback client id,
 * else its client id), else the typed client id. `null` while the file is being read.
 */
function candidateOf(facts: VaultFacts, clientId: string, toml: string, read: Read | null): Candidate {
    if (toml.trim() !== '') {
        if (read?.text !== toml) {
            return null;
        }
        if (!read.result.ok) {
            return { problem: read.result.error };
        }
        const pins = read.result.value;
        if (pins.tenant !== facts.tenant || pins.cache !== facts.cache) {
            return { problem: 'This cache.toml names another tenant or cache than the vault.' };
        }
        if (pins.issuer === null) {
            return { problem: 'The file has no [login] issuer, so it pins no sign-in.' };
        }
        return { pair: { issuer: pins.issuer, clientId: pins.clientId ?? `oxabl-cache:${facts.tenant}` } };
    }
    const typed = clientId.trim();
    if (typed === '') {
        return null;
    }
    if (facts.issuer === null) {
        return { problem: 'The vault pins no issuer. Drop or paste a cache.toml that names one.' };
    }
    return { pair: { issuer: facts.issuer, clientId: typed } };
}

/**
 * Pins another client id, from the owner's own source: a client id typed from the identity
 * provider's console, or the repository's `cache.toml`. The server's new client id is never offered.
 */
export default function RepinForm({ facts, tenantPair, repin, readCacheToml }: Props) {
    const [clientId, setClientId] = useState('');
    const [toml, setToml] = useState('');
    const [read, setRead] = useState<Read | null>(null);
    const [failure, setFailure] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);
    const candidate = candidateOf(facts, clientId, toml, read);

    useEffect(() => {
        if (toml.trim() === '') {
            return;
        }
        let current = true;
        void readCacheToml(toml).then((result) => {
            if (current) {
                setRead({ text: toml, result });
            }
        });
        return () => {
            current = false;
        };
    }, [toml, readCacheToml]);
    const pair = candidate !== null && 'pair' in candidate ? candidate.pair : null;
    const stillDiffers =
        pair !== null &&
        (pair.clientId !== tenantPair.clientId || withoutSlash(pair.issuer) !== withoutSlash(tenantPair.issuer));

    const readFile = (event: ChangeEvent<HTMLInputElement>): void => {
        const file = event.target.files?.[0];
        if (file === undefined) {
            return;
        }
        if (file.size > CACHE_TOML_BYTES_MAX) {
            setFailure('The file is too large to be a cache.toml.');
            return;
        }
        void file.text().then(setToml);
    };

    const submit = async (): Promise<void> => {
        if (pair === null) {
            return;
        }
        setBusy(true);
        setFailure(await repin(pair));
        setBusy(false);
    };

    return (
        <div
            role="group"
            aria-labelledby="repin-title"
            className="flex max-w-2xl flex-col items-start gap-4"
            data-state="repin"
        >
            <h3 id="repin-title" className="text-body">
                Re-pin the vault
            </h3>
            <p>
                Type the client id <code>oxabl-cache join</code> uses (the loopback client's, else the sign-in client's)
                from your identity provider's console, or drop or paste your repository's <code>.oxabl/cache.toml</code>
                . Never copy it from this page: a server that lies would name its own.
            </p>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Loopback client id from the identity provider</FieldLabel>
                <Input
                    value={clientId}
                    onValueChange={(value) => setClientId(value)}
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={256}
                />
            </Field>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Or the repository's cache.toml</FieldLabel>
                <Textarea value={toml} onValueChange={(value) => setToml(value)} spellCheck={false} rows={6} />
            </Field>
            <p className="notice">The file's tenant and cache must be the vault's.</p>
            <label className="notice flex flex-col gap-1">
                Drop or choose the file
                <input type="file" accept=".toml,text/plain" onChange={readFile} />
            </label>
            {candidate !== null && 'problem' in candidate && (
                <p className="notice error" role="alert">
                    {candidate.problem}
                </p>
            )}
            {stillDiffers && (
                <p className="notice error" role="alert" data-state="still-differs">
                    This pair is still not the one the tenant signs in with now. After the re-pin, join requests keep
                    failing until the two agree. Check the value at your identity provider.
                </p>
            )}
            {failure !== null && (
                <p className="notice error" role="alert">
                    {failure}
                </p>
            )}
            <Button data-variant="solid" disabled={busy || pair === null} onClick={() => void submit()}>
                Re-pin the vault
            </Button>
        </div>
    );
}
