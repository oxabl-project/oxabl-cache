import { useEffect, useState } from 'react';
import { usePlace } from '../parts/organization';
import { CALLBACK_PATH, finishSignIn, PROOF_TOKEN_PATH, WIZARD_TOKEN_PATH } from '../sign-in/flow';
import { pendingFinishPath } from '../sign-in/pending';

interface Props {
    tenant: string | null;
}

type Kind = 'sign-in' | 'proof' | 'wizard';

const HEADINGS: Readonly<Record<Kind, { busy: string; working: string; failed: string }>> = {
    'sign-in': { busy: 'Signing in', working: 'Finishing the sign-in…', failed: 'The sign-in did not finish' },
    proof: { busy: 'Checking the sign-in pair', working: 'Finishing the check…', failed: 'The check did not finish' },
    wizard: {
        busy: 'Testing the sign-in',
        working: 'Finishing the test sign-in…',
        failed: 'The test sign-in did not finish',
    },
};

function kindOf(finishPath: string | null, base: string): Kind {
    if (finishPath === `${base}${PROOF_TOKEN_PATH}`) {
        return 'proof';
    }
    return finishPath === `${base}${WIZARD_TOKEN_PATH}` ? 'wizard' : 'sign-in';
}

/**
 * The identity provider sends the browser here. The page trades the answer for a session once; for
 * a tenant admin's check of a new pair, for a proof of the pair; for the hosted wizard's test
 * sign-in, for the proof of a new tenant's pair.
 */
export default function SignInCallback({ tenant }: Props) {
    const { base } = usePlace();
    const [failure, setFailure] = useState<string | null>(null);
    const [kind] = useState<Kind>(() =>
        typeof window === 'undefined' ? 'sign-in' : kindOf(pendingFinishPath(window.sessionStorage), base),
    );

    useEffect(() => {
        const query = new URLSearchParams(window.location.search);
        // The code and state leave the address bar and the history at once.
        window.history.replaceState(window.history.state, '', `${base}${CALLBACK_PATH}`);
        void finishSignIn(query, { origin: window.location.origin, storage: window.sessionStorage }).then(
            (finished) => {
                if (finished.ok) {
                    window.location.replace(finished.value);
                } else {
                    setFailure(finished.error.message);
                }
            },
        );
    }, [base]);

    const again =
        kind === 'proof'
            ? `${base}/settings/sign-in`
            : kind === 'wizard'
              ? `${base}/identity-provider`
              : tenant === null
                ? `${base}/sign-in`
                : `${base}/sign-in?tenant=${encodeURIComponent(tenant)}`;

    return (
        <div className="flex max-w-2xl flex-col gap-6">
            <h1>{HEADINGS[kind].busy}</h1>
            {failure === null ? (
                <p role="status" className="notice">
                    {HEADINGS[kind].working}
                </p>
            ) : (
                <section className="flex flex-col items-start gap-4">
                    <h2>{HEADINGS[kind].failed}</h2>
                    <p className="notice error" role="alert">
                        {failure}
                    </p>
                    <a href={again}>Start again</a>
                </section>
            )}
        </div>
    );
}
