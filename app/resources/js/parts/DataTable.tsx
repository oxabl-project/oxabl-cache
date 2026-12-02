import type { ReactNode } from 'react';

export interface Column<T> {
    heading: string;
    cell: (row: T) => ReactNode;
}

interface Props<T> {
    caption: string;
    columns: readonly Column<T>[];
    rows: readonly T[];
    /** What the panel says when there is no row. */
    empty: string;
    rowKey: (row: T) => string;
}

/** A table of rows, or the sentence that says there are none. */
export default function DataTable<T>({ caption, columns, rows, empty, rowKey }: Props<T>) {
    if (rows.length === 0) {
        return <p className="notice">{empty}</p>;
    }

    return (
        <div className="overflow-x-auto">
            <table className="rows">
                <caption className="sr-only">{caption}</caption>
                <thead>
                    <tr>
                        {columns.map((column) => (
                            <th key={column.heading} scope="col">
                                {column.heading}
                            </th>
                        ))}
                    </tr>
                </thead>
                <tbody>
                    {rows.map((row) => (
                        <tr key={rowKey(row)}>
                            {columns.map((column) => (
                                <td key={column.heading}>{column.cell(row)}</td>
                            ))}
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    );
}
