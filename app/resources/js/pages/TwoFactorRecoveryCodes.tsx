import { Link } from '@inertiajs/react';
import CopyValue from '../parts/CopyValue';

interface Props {
    /** The recovery codes, shown on this page only. */
    codes: string[];
    /** Two-factor sign-in turned on with this answer; otherwise the codes replace older ones. */
    turned_on: boolean;
}

/** The recovery codes, once: the server keeps only their hashes and never shows them again. */
export default function TwoFactorRecoveryCodes({ codes, turned_on }: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Recovery codes</h1>
            <p className="notice" role="status">
                {turned_on
                    ? 'Two-factor sign-in is on.'
                    : 'These codes replace your old recovery codes, which no longer work.'}
            </p>
            <p>
                Keep these codes somewhere safe, apart from your phone. Each one signs you in once without the
                authenticator app. This is the only time the service shows them.
            </p>
            <ul className="flex flex-col gap-1" data-state="recovery-codes">
                {codes.map((code) => (
                    <li key={code}>
                        <code>{code}</code>
                    </li>
                ))}
            </ul>
            <CopyValue label="the recovery codes" value={codes.join('\n')} shown={false} />
            <p>
                <Link href="/account/two-factor">I have kept them</Link>
            </p>
        </div>
    );
}
