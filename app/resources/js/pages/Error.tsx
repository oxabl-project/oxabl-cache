import { Link } from '@inertiajs/react';

interface Props {
    error: {
        status: number;
        message: string;
        /** The way out of the error, when the app knows one. */
        link?: { href: string; label: string };
    };
}

export default function Error({ error }: Props) {
    return (
        <div className="flex flex-col gap-4">
            <div className="text-ink-muted flex items-center gap-4">
                <span className="border-rule text-ink border-r pr-4 text-[1.0625rem] font-medium">{error.status}</span>
                <p className="text-code">{error.message}</p>
            </div>
            {error.link !== undefined && (
                <p>
                    <Link href={error.link.href}>{error.link.label}</Link>
                </p>
            )}
        </div>
    );
}
