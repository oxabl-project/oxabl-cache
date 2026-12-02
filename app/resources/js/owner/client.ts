// The page's end of the owner worker: it starts the worker and sends typed requests.
import workerUrl from './worker.ts?worker&url';
import { decodeReplyMessage, type RequestMessage, type WorkerReply, type WorkerRequest } from './messages';

const POLICY_NAME = 'oxabl-worker';
const CALL_TIMEOUT_MS = 10_000;

let policy: TrustedTypePolicy | undefined;

/**
 * The page requires Trusted Types for scripts, so the worker's address goes through a policy that
 * accepts the built worker's address and nothing else.
 */
function workerScript(): TrustedScriptURL | string {
    if (typeof trustedTypes === 'undefined') {
        return workerUrl;
    }
    const allowed = new URL(workerUrl, location.href).href;
    policy ??= trustedTypes.createPolicy(POLICY_NAME, {
        createScriptURL: (input) => {
            if (new URL(input, location.href).href !== allowed) {
                throw new Error("only the owner worker's address may become a script");
            }
            return allowed;
        },
    });
    return policy.createScriptURL(allowed);
}

export interface OwnerWorker {
    readonly call: (request: WorkerRequest) => Promise<WorkerReply>;
    readonly close: () => void;
}

export function startOwnerWorker(): OwnerWorker {
    const worker = new Worker(workerScript() as string, { type: 'module' });
    const pending = new Map<number, (reply: WorkerReply) => void>();
    let nextId = 0;

    const stop = (message: string): void => {
        worker.terminate();
        for (const settle of pending.values()) {
            settle({ kind: 'failed', message });
        }
        pending.clear();
    };

    worker.addEventListener('message', (event: MessageEvent<unknown>) => {
        const message = decodeReplyMessage(event.data);
        const settle = message === null ? undefined : pending.get(message.id);
        if (message !== null && settle !== undefined) {
            pending.delete(message.id);
            settle(message.reply);
        }
    });
    worker.addEventListener('error', () => stop('The owner module stopped.'));

    return {
        call: (request) =>
            new Promise((resolve) => {
                nextId += 1;
                const message: RequestMessage = { id: nextId, request };
                const timer = setTimeout(() => stop('The owner module did not answer in time.'), CALL_TIMEOUT_MS);
                pending.set(message.id, (reply) => {
                    clearTimeout(timer);
                    resolve(reply);
                });
                worker.postMessage(message);
            }),
        close: () => stop('The owner module was closed.'),
    };
}
