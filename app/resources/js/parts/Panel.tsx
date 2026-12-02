import type { ReactNode } from 'react';

/** A panel's data from the server, or why the server could not give it. */
export type PanelState<T> = { status: 'ready'; value: T } | { status: 'failed'; message: string };

/** What a panel says when the member's scopes do not allow the call that fills it. */
export const NEEDS_TENANT_ADMIN = 'This needs a tenant admin. Your account is not one.';
export const NEEDS_CACHE_ADMIN = 'This needs a cache owner (cache:admin on this cache). Your account does not hold it.';

interface PanelProps {
    id: string;
    title: string;
    /** Sits beside the title, outside the heading, so the panel keeps its name. */
    aside?: ReactNode;
    children: ReactNode;
}

/** One titled section of a page. */
export default function Panel({ id, title, aside, children }: PanelProps) {
    return (
        <section aria-labelledby={`${id}-title`} className="flex flex-col gap-3 border-t pt-6">
            <div className="flex items-center">
                <h2 id={`${id}-title`}>{title}</h2>
                {aside}
            </div>
            {children}
        </section>
    );
}

interface GatedProps<T> {
    /** `null` when the member's scopes do not allow the call, which is then not made. */
    state: PanelState<T> | null;
    needs: string;
    children: (value: T) => ReactNode;
}

/** The body of a panel: its content, or the scope it needs, or the failure of its call. */
export function Gated<T>({ state, needs, children }: GatedProps<T>) {
    if (state === null) {
        return (
            <p className="notice" data-state="needs-admin">
                {needs}
            </p>
        );
    }
    if (state.status === 'failed') {
        return (
            <p className="notice error" role="alert" data-state="error">
                {state.message}
            </p>
        );
    }

    return <>{children(state.value)}</>;
}
