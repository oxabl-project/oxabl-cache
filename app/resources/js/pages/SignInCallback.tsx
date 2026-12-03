import { useEffect, useState } from 'react';
import { usePlace } from '../parts/organization';
import { CALLBACK_PATH, finishSignIn, PROOF_TOKEN_PATH } from '../sign-in/flow';
import { pendingFinishPath } from '../sign-in/pending';

interface Props {
    tenant: string | null;
}

/**
 * The identity provider sends the browser here. The page trades the answer for a session once, or,
 * for a tenant admin's check of a new pair, for a proof of the pair.
 */
export default function SignInCallback({ tenant }: Props) {
    const { base } = usePlace();
    const [failure, setFailure] = useState<string | null>(null);
    const [proof] = useState(() =>
        typeof window === 'undefined'
            ? false
            : pendingFinishPath(window.sessionStorage) === `${base}${PROOF_TOKEN_PATH}`,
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

    const again = proof
        ? `${base}/settings/sign-in`
        : tenant === null
          ? `${base}/sign-in`
          : `${base}/sign-in?tenant=${encodeURIComponent(tenant)}`;

    return (
        <div className="flex max-w-2xl flex-col gap-6">
            <h1>{proof ? 'Checking the sign-in pair' : 'Signing in'}</h1>
            {failure === null ? (
                <p role="status" className="notice">
                    {proof ? 'Finishing the check…' : 'Finishing the sign-in…'}
                </p>
            ) : (
                <section className="flex flex-col items-start gap-4">
                    <h2>{proof ? 'The check did not finish' : 'The sign-in did not finish'}</h2>
                    <p className="notice error" role="alert">
                        {failure}
                    </p>
                    <a href={again}>Start again</a>
                </section>
            )}
        </div>
    );
}
