import { Button } from '@ui-sdk/react/button';
import { SegmentedControl, SegmentedControlItem } from '@ui-sdk/react/segmented-control';
import { useState } from 'react';

export interface CacheTomlView {
    text: string | null;
    /** The file without its `[login]` table; `null` when `text` has none. */
    text_without_login: string | null;
    /** The first `oxabl-cache-client` release that reads the file with its `[login]` table, from its format. */
    min_client: string;
    roster_pending: boolean;
}

const CLIENT_ID_LINE = /^((?:device_|loopback_)?client_id)\s*=/;

/** The file without its client id lines, each a comment, so nobody commits it as a whole file. */
function withoutClientId(text: string): string {
    return text
        .split('\n')
        .map((line) => {
            const key = CLIENT_ID_LINE.exec(line)?.[1];
            return key === undefined ? line : `# ${key}: withheld, see the note below`;
        })
        .join('\n');
}

type Variant = 'with-login' | 'without-login';

/** Clients before 0.4.0 refuse the whole file when it has a `[login]` table. The panel names the client from the file's format. */
export const LOGIN_MIN_CLIENT = '0.4.0';

/**
 * The ready-to-commit `.oxabl/cache.toml`, written by the server, with a copy button. With a
 * sign-in, the file comes with and without its `[login]` table. While the client ids are withheld,
 * the server's values are neither shown nor copyable.
 */
export default function CacheTomlPanel({ file, clientIdWithheld }: { file: CacheTomlView; clientIdWithheld: boolean }) {
    const [copied, setCopied] = useState<string | null>(null);
    const [variant, setVariant] = useState<Variant>('with-login');
    if (file.text === null) {
        return <p className="notice">No owner key is registered, so there is no file to commit yet.</p>;
    }
    const plain = file.text_without_login;
    const withLogin = plain === null || variant === 'with-login';
    const withheld = clientIdWithheld && withLogin;
    let text = plain;
    if (withLogin) {
        text = clientIdWithheld ? withoutClientId(file.text) : file.text;
    }
    const copy = async (): Promise<void> => {
        if (withheld || text === null) {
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
                    The tenant's sign-in changed since this vault was pinned, so this page does not show the client ids.
                    Confirm the new loopback client id in the identity provider's console and re-pin the vault in the
                    Owner key panel before you use this file.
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
            {plain !== null && (
                <>
                    <p data-testid="login-min-client">
                        The <code>[login]</code> table pins where people sign in. It needs{' '}
                        <code>oxabl-cache-client</code> {file.min_client} or later: an older client, including every{' '}
                        <code>oxabl</code> release that embeds one, refuses the whole file and turns the remote cache
                        off. Commit the file without <code>[login]</code> while any developer or CI job still runs an
                        older client; until you add the table, <code>join</code> and <code>login</code> need{' '}
                        <code>--issuer</code>, and <code>owner vault</code> and <code>approve</code> do not run.
                    </p>
                    <SegmentedControl
                        aria-label="Sign-in table"
                        value={variant}
                        onValueChange={(next) => {
                            if (next === 'with-login' || next === 'without-login') {
                                setVariant(next);
                                setCopied(null);
                            }
                        }}
                    >
                        <SegmentedControlItem value="with-login">With [login]</SegmentedControlItem>
                        <SegmentedControlItem value="without-login">Without [login]</SegmentedControlItem>
                    </SegmentedControl>
                </>
            )}
            <pre tabIndex={0} data-testid="cache-toml" className="overflow-x-auto">
                <code>{text}</code>
            </pre>
            <p className="flex items-center gap-4">
                <Button onClick={copy} disabled={withheld}>
                    Copy cache.toml
                </Button>
                <span role="status">{copied}</span>
            </p>
        </div>
    );
}
