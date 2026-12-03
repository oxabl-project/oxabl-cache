import type { ReactNode } from 'react';

/** Labelled values: a term and its description, in rows. */
export default function Facts({ rows }: { rows: readonly (readonly [string, ReactNode])[] }) {
    return (
        <dl className="facts">
            {rows.map(([term, value]) => (
                <div key={term} className="contents">
                    <dt>{term}</dt>
                    <dd>{value}</dd>
                </div>
            ))}
        </dl>
    );
}
