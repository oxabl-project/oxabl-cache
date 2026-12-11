import { Button } from '@ui-sdk/react/button';
import { Field, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { useCallback, useEffect, useRef, useState } from 'react';
import { type OwnerWorker, startOwnerWorker } from '../owner/client';
import { fetchIssuerKeys } from '../owner/issuer-keys';
import { LABEL_CHARS_MAX } from '../owner/limits';
import { usePlace } from './organization';
import type { ChosenRole, JoiningRole, PassReport, Review, SignInPair, VaultFacts } from '../owner/messages';
import DataTable from './DataTable';
import Facts from './Facts';
import { formatInstant, formatRelative } from './format';
import Panel, { Gated, NEEDS_CACHE_ADMIN, type PanelState } from './Panel';
import RepinForm from './RepinForm';
import TakeOwnerScopeButton from './TakeOwnerScopeButton';

export const VAULT_COMMAND = 'oxabl-cache owner vault';
export const APPROVE_COMMAND = 'oxabl-cache approve --admit groups=<group>';
const TRUST_NOTE =
    'The owner key stays in this tab, inside the owner module, until you lock it or close the tab. It is never sent anywhere. Whoever controls this app could serve a page that steals it, so unlock it only on a dashboard you trust.';
const PINS_DIFFER =
    "The tenant's sign-in no longer matches the issuer and loopback client id this vault pins, so this page approves nothing. Re-pin the vault in the Owner key panel.";
const NO_SIGN_IN = 'The tenant has no sign-in pair, so this page cannot check a join request.';
const DESCRIPTOR_HEAD_CHARS = 32;
const DESCRIPTOR_TAIL_CHARS = 8;

export interface VaultView {
    version: number;
    updated_at: number;
}

/** The tenant's issuer and the client id its join tokens carry: the loopback flow's. */
export interface SignInView {
    issuer: string;
    client_id: string;
}

export interface OwnerPanelsProps {
    tenant: string;
    cache: string;
    tenantAdmin: boolean;
    rosterVersion: number;
    vault: PanelState<VaultView | null> | null;
    joinRequests: PanelState<number> | null;
    signIn: PanelState<SignInView | null>;
    /** The origins the page's policy lets it reach. */
    reachable: string[];
    now: number;
    /** Tells the page whether an open vault's pins differ from the tenant's sign-in. */
    onPinsDiffer: (differ: boolean) => void;
}

type Phase =
    | { kind: 'locked' }
    | { kind: 'created'; worker: OwnerWorker; facts: VaultFacts; passphrase: string; problem: string | null }
    | { kind: 'unlocked'; worker: OwnerWorker; facts: VaultFacts };

function withoutSlash(address: string): string {
    return address.endsWith('/') ? address.slice(0, -1) : address;
}

function tenantPairOf(signIn: PanelState<SignInView | null>): SignInPair | null {
    return signIn.status === 'ready' && signIn.value !== null
        ? { issuer: signIn.value.issuer, clientId: signIn.value.client_id }
        : null;
}

function pinsMatch(facts: VaultFacts, pair: SignInPair): boolean {
    return (
        facts.issuer !== null &&
        withoutSlash(facts.issuer) === withoutSlash(pair.issuer) &&
        facts.clientId === pair.clientId
    );
}

/** A descriptor with its middle cut out; the full text is the cell's title. */
function shortDescriptor(descriptor: string): string {
    if (descriptor.length <= DESCRIPTOR_HEAD_CHARS + DESCRIPTOR_TAIL_CHARS + 1) {
        return descriptor;
    }
    return `${descriptor.slice(0, DESCRIPTOR_HEAD_CHARS)}…${descriptor.slice(-DESCRIPTOR_TAIL_CHARS)}`;
}

/** The "Owner key" and "Join requests" panels, which share one owner module and its lock state. */
export default function OwnerPanels(props: OwnerPanelsProps) {
    const [phase, setPhase] = useState<Phase>({ kind: 'locked' });
    const [pending, setPending] = useState<number | null>(
        props.joinRequests?.status === 'ready' ? props.joinRequests.value : null,
    );
    const worker = phase.kind === 'locked' ? null : phase.worker;
    const current = useRef(worker);
    current.current = worker;
    useEffect(() => () => void current.current?.lock(), []);

    const openFacts = phase.kind === 'locked' ? null : phase.facts;
    const tenantPair = tenantPairOf(props.signIn);
    const pinsDiffer = openFacts !== null && tenantPair !== null && !pinsMatch(openFacts, tenantPair);
    const { onPinsDiffer } = props;
    useEffect(() => {
        onPinsDiffer(pinsDiffer);
    }, [pinsDiffer, onPinsDiffer]);

    const lock = async (): Promise<void> => {
        await worker?.lock();
        setPhase({ kind: 'locked' });
    };

    return (
        <>
            <Panel id="owner-vault" title="Owner key">
                {props.vault === null && props.tenantAdmin && props.rosterVersion === 0 ? (
                    <TakeOwnerScope cache={props.cache} />
                ) : (
                    <Gated state={props.vault} needs={NEEDS_CACHE_ADMIN}>
                        {(stored) => (
                            <OwnerKey {...props} stored={stored} phase={phase} setPhase={setPhase} lock={lock} />
                        )}
                    </Gated>
                )}
            </Panel>
            <Panel id="join-requests" title="Join requests" aside={<PendingBadge count={pending} />}>
                <Gated state={props.joinRequests} needs={NEEDS_CACHE_ADMIN}>
                    {(count) =>
                        phase.kind === 'unlocked' ? (
                            <Approvals
                                worker={phase.worker}
                                facts={phase.facts}
                                signIn={props.signIn}
                                reachable={props.reachable}
                                now={props.now}
                                onCount={setPending}
                            />
                        ) : (
                            <LockedRequests count={count} />
                        )
                    }
                </Gated>
            </Panel>
        </>
    );
}

function PendingBadge({ count }: { count: number | null }) {
    if (count === null || count === 0) {
        return null;
    }

    return (
        <span className="badge" data-testid="pending-badge" aria-label={`${String(count)} pending join requests`}>
            {count} pending
        </span>
    );
}

interface OwnerKeyProps extends OwnerPanelsProps {
    stored: VaultView | null;
    phase: Phase;
    setPhase: (phase: Phase) => void;
    lock: () => Promise<void>;
}

function OwnerKey({ stored, phase, setPhase, lock, ...props }: OwnerKeyProps) {
    if (phase.kind === 'created') {
        return (
            <NewPassphrase
                passphrase={phase.passphrase}
                problem={phase.problem}
                kept={() => setPhase({ kind: 'unlocked', worker: phase.worker, facts: phase.facts })}
            />
        );
    }
    if (phase.kind === 'unlocked') {
        return (
            <Unlocked
                facts={phase.facts}
                tenantPair={tenantPairOf(props.signIn)}
                lock={lock}
                readCacheToml={phase.worker.readCacheToml}
                repin={async (pair) => {
                    const done = await phase.worker.repin(pair);
                    if (done.ok) {
                        setPhase({ kind: 'unlocked', worker: phase.worker, facts: done.value });
                        return null;
                    }
                    if (done.error.includes('locked again')) {
                        setPhase({ kind: 'locked' });
                    }
                    return done.error;
                }}
            />
        );
    }
    if (stored !== null) {
        return (
            <Locked
                cache={props.cache}
                stored={stored}
                unlocked={(worker, facts) => setPhase({ kind: 'unlocked', worker, facts })}
            />
        );
    }
    const pair = tenantPairOf(props.signIn);
    if (props.rosterVersion === 0 && props.tenantAdmin && pair !== null) {
        return (
            <CreateOwner
                tenant={props.tenant}
                cache={props.cache}
                pair={pair}
                created={(worker, facts, passphrase, problem) =>
                    setPhase({ kind: 'created', worker, facts, passphrase, problem })
                }
            />
        );
    }

    return <NoVault rosterVersion={props.rosterVersion} />;
}

/** A tenant admin without the owner's scopes on a cache that has no roster yet. */
function TakeOwnerScope({ cache }: { cache: string }) {
    return (
        <div className="flex max-w-2xl flex-col items-start gap-4" data-state="take-owner-scope">
            <p>
                This cache has no roster yet, and your session does not hold the owner's scopes on it (cache:admin). As
                a tenant admin you can take them: you then sign in again, and this panel makes the first owner. If the
                cache already holds owner keys, its owner may be publishing it from the command line: the page asks you
                to confirm before it takes them.
            </p>
            <TakeOwnerScopeButton cache={cache} />
        </div>
    );
}

function NoVault({ rosterVersion }: { rosterVersion: number }) {
    return (
        <div className="flex flex-col gap-3" data-state="no-vault">
            <p>
                This account has no owner vault for this cache.{' '}
                {rosterVersion === 0
                    ? 'A tenant admin makes the first owner here, once the tenant has a sign-in pair.'
                    : 'An owner makes one once, in a checkout of the repository:'}
            </p>
            {rosterVersion !== 0 && (
                <pre tabIndex={0} data-testid="vault-command">
                    <code>{VAULT_COMMAND}</code>
                </pre>
            )}
            <p className="notice">
                The command prints a passphrase once. Keep it in your password manager: it is the only way to open the
                vault, and nobody can recover it.
            </p>
        </div>
    );
}

function CreateOwner({
    tenant,
    cache,
    pair,
    created,
}: {
    tenant: string;
    cache: string;
    pair: SignInPair;
    created: (worker: OwnerWorker, facts: VaultFacts, passphrase: string, problem: string | null) => void;
}) {
    const { base } = usePlace();
    const [label, setLabel] = useState('owner');
    const [failure, setFailure] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);
    const submit = async (): Promise<void> => {
        setBusy(true);
        setFailure(null);
        const started = startOwnerWorker(base);
        if (!started.ok) {
            setFailure(started.error);
            setBusy(false);
            return;
        }
        const made = await started.value.create({ tenant, cache, label: label.trim(), pair });
        if (made.ok) {
            created(started.value, made.value.facts, made.value.passphrase, made.value.problem);
            return;
        }
        await started.value.lock();
        setFailure(made.error);
        setBusy(false);
    };

    return (
        <div className="flex max-w-2xl flex-col items-start gap-4" data-state="create">
            <p>
                This cache has no roster yet. Make its first owner here: this tab makes the owner key, seals it in a
                vault under a new passphrase, registers its public key and publishes the first roster.
            </p>
            <Facts
                rows={[
                    ['Pinned issuer', <code key="issuer">{pair.issuer}</code>],
                    ['Pinned loopback client id', <code key="client">{pair.clientId}</code>],
                ]}
            />
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Your name in the roster</FieldLabel>
                <Input
                    value={label}
                    onValueChange={(value) => setLabel(value)}
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={LABEL_CHARS_MAX}
                />
            </Field>
            {failure !== null && (
                <p className="notice error" role="alert">
                    {failure}
                </p>
            )}
            <Button data-variant="solid" disabled={busy || label.trim() === ''} onClick={() => void submit()}>
                Make the owner key
            </Button>
        </div>
    );
}

function NewPassphrase({
    passphrase,
    problem,
    kept,
}: {
    passphrase: string;
    problem: string | null;
    kept: () => void;
}) {
    return (
        <div className="flex max-w-2xl flex-col items-start gap-4" data-state="created">
            {problem !== null && (
                <p className="notice error" role="alert">
                    {problem}
                </p>
            )}
            <p>
                The owner key is made and its vault is stored. This is the vault's passphrase. It is shown once: keep it
                in your password manager. It is the only way to open the vault, and nobody can recover it.
            </p>
            <pre tabIndex={0}>
                <code data-testid="new-passphrase">{passphrase}</code>
            </pre>
            <Button data-variant="solid" onClick={kept}>
                I have kept the passphrase
            </Button>
        </div>
    );
}

function Locked({
    cache,
    stored,
    unlocked,
}: {
    cache: string;
    stored: VaultView;
    unlocked: (worker: OwnerWorker, facts: VaultFacts) => void;
}) {
    const { base } = usePlace();
    const [passphrase, setPassphrase] = useState('');
    const [failure, setFailure] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);
    const submit = async (): Promise<void> => {
        const given = passphrase;
        setPassphrase('');
        if (given === '') {
            return;
        }
        setBusy(true);
        setFailure(null);
        const started = startOwnerWorker(base);
        if (!started.ok) {
            setFailure(started.error);
            setBusy(false);
            return;
        }
        const opened = await started.value.unlock(cache, given);
        if (opened.ok) {
            unlocked(started.value, opened.value);
            return;
        }
        await started.value.lock();
        setFailure(opened.error);
        setBusy(false);
    };

    return (
        <div className="flex max-w-2xl flex-col items-start gap-4" data-state="locked">
            <p>
                The owner key is locked. A sealed vault is stored: version {stored.version}, saved{' '}
                {formatInstant(stored.updated_at)}. Enter its passphrase to approve join requests here.
            </p>
            <Field className="flex w-full flex-col gap-1">
                <FieldLabel>Vault passphrase</FieldLabel>
                <Input
                    type="password"
                    value={passphrase}
                    onValueChange={(value) => setPassphrase(value)}
                    onKeyDown={(event) => {
                        if (event.key === 'Enter') {
                            void submit();
                        }
                    }}
                    autoComplete="current-password"
                    spellCheck={false}
                />
            </Field>
            {failure !== null && (
                <p className="notice error" role="alert" id="owner-vault-message">
                    {failure}
                </p>
            )}
            <Button data-variant="solid" disabled={busy} onClick={() => void submit()}>
                Unlock
            </Button>
        </div>
    );
}

function Unlocked({
    facts,
    tenantPair,
    lock,
    repin,
    readCacheToml,
}: {
    facts: VaultFacts;
    tenantPair: SignInPair | null;
    lock: () => Promise<void>;
    repin: (pair: SignInPair) => Promise<string | null>;
    readCacheToml: OwnerWorker['readCacheToml'];
}) {
    const [notice, setNotice] = useState<string | null>(null);
    const differs = tenantPair !== null && !pinsMatch(facts, tenantPair);

    return (
        <div className="flex flex-col gap-4" data-state="unlocked">
            <Facts
                rows={[
                    ['Status', 'Unlocked'],
                    [
                        'Owner signing key',
                        <code key="key" data-testid="owner-signing-key">
                            {facts.signingKey}
                        </code>,
                    ],
                    ['Pinned issuer', <code key="issuer">{facts.issuer ?? 'none'}</code>],
                    [
                        'Pinned loopback client id',
                        <code key="client" data-testid="pinned-client-id">
                            {facts.clientId}
                        </code>,
                    ],
                    ['Cache', 'This vault belongs to this cache.'],
                ]}
            />
            {differs && (
                <p className="notice error" role="alert" data-state="pins-differ">
                    The tenant's sign-in no longer matches the issuer and loopback client id this vault pins, so this
                    page approves nothing. Re-pin the vault from your own copy of the client id.
                </p>
            )}
            {notice !== null && (
                <p className="notice" role="status">
                    {notice}
                </p>
            )}
            {differs && (
                <RepinForm
                    facts={facts}
                    tenantPair={tenantPair}
                    readCacheToml={readCacheToml}
                    repin={async (pair) => {
                        const problem = await repin(pair);
                        if (problem === null) {
                            setNotice('The vault is re-pinned and stored again.');
                        }
                        return problem;
                    }}
                />
            )}
            <p className="notice">{TRUST_NOTE}</p>
            <p>
                <Button onClick={() => void lock()}>Lock</Button>
            </p>
        </div>
    );
}

function LockedRequests({ count }: { count: number }) {
    return (
        <div className="flex flex-col gap-3" data-state="locked">
            <p className={count === 0 ? 'notice' : undefined}>
                {count === 0
                    ? 'No join request is pending.'
                    : `${String(count)} join ${count === 1 ? 'request is' : 'requests are'} pending. Unlock the owner key to check and approve them here, or approve them with the CLI in a checkout of the repository:`}
            </p>
            {count > 0 && (
                <pre tabIndex={0} data-testid="approve-command">
                    <code>{APPROVE_COMMAND}</code>
                </pre>
            )}
        </div>
    );
}

type ReviewState =
    | { status: 'loading' }
    | { status: 'refused'; message: string }
    | { status: 'ready'; review: Review; keys: Uint8Array | null; problem: string | null };

type Message = { kind: 'ok' | 'error'; text: string } | null;

function reportText(report: PassReport): string {
    const parts: string[] = [];
    if (report.rosterVersion !== null) {
        parts.push(`Added ${report.added.join(', ')} to the roster (version ${String(report.rosterVersion)}).`);
    }
    if (report.rejected > 0) {
        parts.push(`Marked ${String(report.rejected)} rejected.`);
    }
    if (parts.length === 0) {
        parts.push('Nothing was added.');
    }
    return [...parts, ...report.problems].join(' ');
}

function Approvals({
    worker,
    facts,
    signIn,
    reachable,
    now,
    onCount,
}: {
    worker: OwnerWorker;
    facts: VaultFacts;
    signIn: PanelState<SignInView | null>;
    reachable: string[];
    now: number;
    onCount: (count: number) => void;
}) {
    const [state, setState] = useState<ReviewState>({ status: 'loading' });
    const [roles, setRoles] = useState<Record<string, JoiningRole | 'leave'>>({});
    const [message, setMessage] = useState<Message>(null);
    const [busy, setBusy] = useState(false);
    const pair = tenantPairOf(signIn);

    const load = useCallback(async (): Promise<void> => {
        const pair = tenantPairOf(signIn);
        if (signIn.status === 'failed') {
            setState({ status: 'refused', message: `The tenant's sign-in could not be read: ${signIn.message}` });
            return;
        }
        if (pair === null) {
            setState({ status: 'refused', message: NO_SIGN_IN });
            return;
        }
        if (!pinsMatch(facts, pair)) {
            setState({ status: 'refused', message: PINS_DIFFER });
            return;
        }
        const listed = await worker.review(null, pair);
        if (!listed.ok) {
            setState({ status: 'refused', message: listed.error });
            return;
        }
        onCount(listed.value.requests.length);
        if (listed.value.requests.length === 0 || facts.issuer === null) {
            setState({ status: 'ready', review: listed.value, keys: null, problem: null });
            return;
        }
        const keys = await fetchIssuerKeys(facts.issuer, reachable);
        if (!keys.ok) {
            setState({ status: 'ready', review: listed.value, keys: null, problem: keys.error });
            return;
        }
        const checked = await worker.review(keys.value, pair);
        setState(
            checked.ok
                ? { status: 'ready', review: checked.value, keys: keys.value, problem: null }
                : { status: 'ready', review: listed.value, keys: null, problem: checked.error },
        );
    }, [worker, facts, signIn, reachable, onCount]);

    useEffect(() => {
        void load();
    }, [load]);

    // The outcome of the last pass stays in view whatever the next read finds.
    const outcome = message !== null && (
        <p
            id="join-requests-message"
            className={message.kind === 'error' ? 'notice error' : 'notice'}
            role={message.kind === 'error' ? 'alert' : 'status'}
        >
            {message.text}
        </p>
    );
    if (state.status === 'loading') {
        return (
            <div className="flex flex-col gap-3">
                {outcome}
                <p className="notice">Checking the join requests.</p>
            </div>
        );
    }
    if (state.status === 'refused') {
        return (
            <div className="flex flex-col gap-3">
                {outcome}
                <p className="notice error" role="alert" data-state="refused">
                    {state.message}
                </p>
            </div>
        );
    }
    const { review, keys, problem } = state;
    const verified = review.requests.filter((request) => request.verdict === 'verified');
    const add = async (): Promise<void> => {
        if (keys === null || pair === null) {
            return;
        }
        const chosen: ChosenRole[] = verified
            .map((request) => ({ id: request.id, role: roles[request.id] ?? 'reader' }))
            .filter((choice): choice is ChosenRole => choice.role !== 'leave');
        setBusy(true);
        setMessage(null);
        const done = await worker.approve(keys, chosen, pair);
        setMessage(
            done.ok
                ? { kind: done.value.problems.length === 0 ? 'ok' : 'error', text: reportText(done.value) }
                : { kind: 'error', text: done.error },
        );
        setBusy(false);
        await load();
    };

    return (
        <div className="flex flex-col gap-3" data-state="unlocked">
            <p>
                This browser checked each sign-in itself, against the issuer your vault pins: the issuer's keys, the
                signature, the audience, the age, and the device the sign-in is bound to. It trusted nothing the server
                said.
            </p>
            {problem !== null && (
                <p className="notice error" role="alert">
                    The sign-ins could not be checked: {problem}
                </p>
            )}
            <DataTable
                caption="Pending join requests"
                empty="No join request is waiting."
                rowKey={(request) => request.id}
                rows={review.requests}
                columns={[
                    { heading: 'Who', cell: (request) => request.label },
                    {
                        heading: 'Asked',
                        cell: (request) =>
                            `${formatRelative(request.createdAt, now)} (${formatInstant(request.createdAt)})`,
                    },
                    {
                        heading: 'Device descriptor',
                        cell: (request) => (
                            <code title={request.descriptor}>{shortDescriptor(request.descriptor)}</code>
                        ),
                    },
                    {
                        heading: 'Sign-in check',
                        cell: (request) =>
                            request.verdict === 'rejected'
                                ? `rejected: ${request.reason ?? 'the sign-in did not verify'}`
                                : request.verdict === 'verified'
                                  ? 'verified'
                                  : 'not checked',
                    },
                    {
                        heading: 'Role',
                        cell: (request) =>
                            request.verdict === 'verified' ? (
                                <select
                                    aria-label={`Role for ${request.label}`}
                                    className="border-rule-strong bg-paper text-ink border px-2 py-1"
                                    value={roles[request.id] ?? 'reader'}
                                    onChange={(event) =>
                                        setRoles({
                                            ...roles,
                                            [request.id]: event.target.value as JoiningRole | 'leave',
                                        })
                                    }
                                >
                                    <option value="reader">reader</option>
                                    <option value="developer">developer</option>
                                    <option value="leave">leave waiting</option>
                                </select>
                            ) : (
                                ''
                            ),
                    },
                ]}
            />
            {outcome}
            <p>
                <Button
                    data-variant="solid"
                    disabled={busy || keys === null || verified.length === 0}
                    onClick={() => void add()}
                >
                    Add to the roster
                </Button>
            </p>
        </div>
    );
}
