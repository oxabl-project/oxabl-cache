// The messages between the page and the owner worker. Both sides import this file, so neither
// reads a message any other way.

export type WorkerRequest = { readonly kind: 'generatePassphrase' };

export type WorkerReply =
    | { readonly kind: 'passphrase'; readonly words: number }
    | { readonly kind: 'failed'; readonly message: string };

export interface RequestMessage {
    readonly id: number;
    readonly request: WorkerRequest;
}

export interface ReplyMessage {
    readonly id: number;
    readonly reply: WorkerReply;
}

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === 'object' && value !== null;
}

export function decodeRequestMessage(data: unknown): RequestMessage | null {
    if (!isRecord(data) || typeof data.id !== 'number' || !isRecord(data.request)) {
        return null;
    }
    return data.request.kind === 'generatePassphrase' ? { id: data.id, request: { kind: 'generatePassphrase' } } : null;
}

export function decodeReplyMessage(data: unknown): ReplyMessage | null {
    if (!isRecord(data) || typeof data.id !== 'number' || !isRecord(data.reply)) {
        return null;
    }
    const { reply } = data;
    if (reply.kind === 'passphrase' && typeof reply.words === 'number') {
        return { id: data.id, reply: { kind: 'passphrase', words: reply.words } };
    }
    if (reply.kind === 'failed' && typeof reply.message === 'string') {
        return { id: data.id, reply: { kind: 'failed', message: reply.message } };
    }
    return null;
}
