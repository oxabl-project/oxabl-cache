export interface Notice {
    kind: 'ok' | 'error';
    message: string;
}

/** A one-time message from the server's flash, if it has the shape of one. */
export function noticeOf(value: unknown): Notice | null {
    if (typeof value !== 'object' || value === null) {
        return null;
    }
    const { kind, message } = value as Record<string, unknown>;
    return (kind === 'ok' || kind === 'error') && typeof message === 'string' ? { kind, message } : null;
}
