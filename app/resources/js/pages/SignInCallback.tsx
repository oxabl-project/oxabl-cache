import { useEffect, useState } from 'react';
import { CALLBACK_PATH, finishSignIn } from '../sign-in/flow';

interface Props {
    tenant: string | null;
}

/** The identity provider sends the browser here. The page trades the answer for a session once. */
export default function SignInCallback({ tenant }: Props) {
    const [failure, setFailure] = useState<string | null>(null);

    useEffect(() => {
        const query = new URLSearchParams(window.location.search);
        // The code and state leave the address bar and the history at once.
        window.history.replaceState(window.history.state, '', CALLBACK_PATH);
        void finishSignIn(query, { origin: window.location.origin, storage: window.sessionStorage }).then(
            (finished) => {
                if (finished.ok) {
                    window.location.replace(finished.value);
                } else {
                    setFailure(finished.error.message);
                }
            },
        );
    }, []);

    const again = tenant === null ? '/sign-in' : `/sign-in?tenant=${encodeURIComponent(tenant)}`;

    return (
        <div className="flex max-w-2xl flex-col gap-6">
            <h1>Signing in</h1>
            {failure === null ? (
                <p role="status" className="notice">
                    Finishing the sign-in…
                </p>
            ) : (
                <section className="flex flex-col items-start gap-4">
                    <h2>The sign-in did not finish</h2>
                    <p className="notice error" role="alert">
                        {failure}
                    </p>
                    <a href={again}>Start again</a>
                </section>
            )}
        </div>
    );
}
