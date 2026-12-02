import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';

export interface CacheTomlView {
    text: string | null;
    roster_pending: boolean;
}

const CLIENT_ID_LINE = /^client_id\s*=/;

/** The file without its client id line, which stands as a comment so nobody commits it as a whole file. */
function withoutClientId(text: string): string {
    return text
        .split('\n')
        .map((line) => (CLIENT_ID_LINE.test(line) ? '# client_id: withheld, see the note below' : line))
        .join('\n');
}

/**
 * The ready-to-commit `.oxabl/cache.toml`, written by the server, with a copy button. While the
 * client id is withheld, the server's value is neither shown nor copyable.
 */
export default function CacheTomlPanel({ file, clientIdWithheld }: { file: CacheTomlView; clientIdWithheld: boolean }) {
    const [copied, setCopied] = useState<string | null>(null);
    if (file.text === null) {
        return <p className="notice">No owner key is registered, so there is no file to commit yet.</p>;
    }
    const text = clientIdWithheld ? withoutClientId(file.text) : file.text;
    const copy = async (): Promise<void> => {
        if (clientIdWithheld) {
            return;
        }
        try {
            await navigator.clipboard.writeText(text);
            setCopied('Copied.');
        } catch {
            setCopied('The browser refused to copy. Select the text and copy it.');
        }
    };

    return (
        <div className="flex flex-col gap-3">
            {clientIdWithheld && (
                <p className="notice error" role="alert" data-state="client-id-withheld">
                    The tenant's sign-in changed since this vault was pinned, so this page does not show the client id.
                    Confirm the new client id in the identity provider's console and re-pin the vault in the Owner key
                    panel before you use this file.
                </p>
            )}
            {file.roster_pending ? (
                <p className="notice">
                    This cache has no roster yet. Publish the first roster before you commit the file.
                </p>
            ) : (
                <p>
                    Commit this file as <code>.oxabl/cache.toml</code> at the repository root. It holds no secret.
                </p>
            )}
            <pre tabIndex={0} data-testid="cache-toml" className="overflow-x-auto">
                <code>{text}</code>
            </pre>
            <p className="flex items-center gap-4">
                <Button onClick={copy} disabled={clientIdWithheld}>
                    Copy cache.toml
                </Button>
                <span role="status">{copied}</span>
            </p>
        </div>
    );
}
