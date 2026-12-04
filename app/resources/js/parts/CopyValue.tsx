import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';

/**
 * A value to enter somewhere else, such as at the identity provider, with a button that copies it.
 * `shown` is false when the page already shows the value, as a block.
 */
export default function CopyValue({ label, value, shown = true }: { label: string; value: string; shown?: boolean }) {
    const [said, setSaid] = useState('');
    const copy = async (): Promise<void> => {
        try {
            await navigator.clipboard.writeText(value);
            setSaid('Copied.');
        } catch {
            setSaid('The browser refused to copy. Select the text and copy it.');
        }
    };

    return (
        <span className="flex flex-wrap items-center gap-3">
            {shown && <code className="break-all">{value}</code>}
            <Button aria-label={`Copy ${label}`} onClick={() => void copy()}>
                Copy
            </Button>
            <span role="status" className="notice">
                {said}
            </span>
        </span>
    );
}
