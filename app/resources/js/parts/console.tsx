import { Link } from '@inertiajs/react';
import { TextField } from './AccountForm';

/** A panel's value from the server, or why the server did not give it (such as a missing scope). */
export type Loaded<T> = { status: 'ready'; value: T } | { status: 'failed'; message: string };

export interface TenantRow {
    id: string;
    name: string;
    status: string;
    hard_bytes: number | null;
    egress_bytes: number | null;
    rate: number;
    burst: number;
    created_at: number;
    suspended_at: number | null;
    /** When a scoped delete may run: 30 days after the suspension. */
    deletable_at: number | null;
    organization: { id: string; name: string; status: string } | null;
}

export interface TenantUsage {
    stored_byte_days: number;
    /** The month's stored bytes on average. */
    stored_bytes: number;
    egress_bytes: number;
    requests: number;
    metrics: Record<string, number>;
}

/** The console's pages. */
export function ConsoleNav() {
    return (
        <nav aria-label="Console" className="font-chrome text-chrome flex flex-wrap gap-4 uppercase">
            <Link className="text-ink-muted hover:text-ink" href="/console">
                tenants
            </Link>
            <Link className="text-ink-muted hover:text-ink" href="/console/health">
                health
            </Link>
        </nav>
    );
}

/** The reason every console action asks for; the console audit keeps it. */
export function ReasonField({ error }: { error?: string | undefined }) {
    return (
        <TextField
            name="reason"
            label="Reason"
            autoComplete="off"
            maxLength={500}
            description="Kept in the console's audit log with what changed."
            error={error}
        />
    );
}

/** A loaded panel's content, or the server's refusal in words. */
export function Failed({ message }: { message: string }) {
    return (
        <p className="notice error" role="alert" data-state="error">
            {message}
        </p>
    );
}
