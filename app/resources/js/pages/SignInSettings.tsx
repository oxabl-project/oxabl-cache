import { usePage } from '@inertiajs/react';
import AccessPoliciesPanel from '../parts/AccessPoliciesPanel';
import FlowClientsPanel from '../parts/FlowClientsPanel';
import ProofConfirmation from '../parts/ProofConfirmation';
import SignInPairPanel from '../parts/SignInPairPanel';
import type { AccessPolicy, CacheChoice, Issuer, Panel, SignInPair, WaitingProof } from '../parts/settings';

interface Props {
    tenant: string;
    sign_in: Panel<SignInPair | null>;
    issuers: Panel<Issuer[]>;
    policies: Panel<AccessPolicy[]>;
    caches: CacheChoice[];
    proof: WaitingProof | null;
}

interface Notice {
    kind: 'ok' | 'error';
    message: string;
}

function noticeOf(value: unknown): Notice | null {
    if (typeof value !== 'object' || value === null) {
        return null;
    }
    const { kind, message } = value as Record<string, unknown>;
    return (kind === 'ok' || kind === 'error') && typeof message === 'string' ? { kind, message } : null;
}

/** How people of the tenant sign in. Everything comes with the page, so nothing on it moves after the first paint. */
export default function SignInSettings({ tenant, sign_in, issuers, policies, caches, proof }: Props) {
    const notice = noticeOf(usePage().flash['notice']);

    return (
        <div className="flex flex-col gap-8">
            <div className="flex flex-col gap-2">
                <h1>Sign-in settings</h1>
                <p className="notice">
                    Tenant <code>{tenant}</code>
                </p>
            </div>
            {notice?.kind === 'error' ? (
                <p className="notice error" role="alert">
                    {notice.message}
                </p>
            ) : (
                <p className="notice min-h-[1.75rem]" role="status">
                    {notice?.message ?? ''}
                </p>
            )}
            {proof !== null && <ProofConfirmation proof={proof} />}
            <SignInPairPanel signIn={sign_in} issuers={issuers} />
            {sign_in.status === 'ready' && sign_in.value !== null && <FlowClientsPanel pair={sign_in.value} />}
            <AccessPoliciesPanel policies={policies} issuers={issuers} caches={caches} />
        </div>
    );
}
