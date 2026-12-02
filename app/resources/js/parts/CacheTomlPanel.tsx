import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';

export interface CacheTomlView {
    text: string | null;
    roster_pending: boolean;
}

/** The ready-to-commit `.oxabl/cache.toml`, written by the server, with a copy button. */
export default function CacheTomlPanel({ file }: { file: CacheTomlView }) {
    const [copied, setCopied] = useState<string | null>(null);
    if (file.text === null) {
        return <p className="notice">No owner key is registered, so there is no file to commit yet.</p>;
    }
    const text = file.text;
    const copy = async (): Promise<void> => {
        try {
            await navigator.clipboard.writeText(text);
            setCopied('Copied.');
        } catch {
            setCopied('The browser refused to copy. Select the text and copy it.');
        }
    };

    return (
        <div className="flex flex-col gap-3">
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
                <Button onClick={copy}>Copy cache.toml</Button>
                <span role="status">{copied}</span>
            </p>
        </div>
    );
}
