// The owner worker: the only code that calls the WebAssembly build. It holds at most one unlocked
// vault. The page sends the passphrase once and gets back only public facts. It imports no package.
import init from '../wasm/oxabl_cache_web_crypto.js';
import { OWNER_FAILURE_CHARS_MAX } from './limits';
import {
    decodeRequestMessage,
    fitsMessage,
    type ReplyMessage,
    type RequestMessage,
    type WorkerReply,
} from './messages';
import { createSession } from './vault-session';

// The listener is added before the module is ready, so no message sent early is lost.
const ready = init();
const handle = createSession();
// One request at a time, in the order they came.
let queue: Promise<void> = Promise.resolve();

function failed(error: unknown): WorkerReply {
    return { kind: 'failed', message: String(error).slice(0, OWNER_FAILURE_CHARS_MAX) };
}

async function respond({ id, request }: RequestMessage): Promise<void> {
    let reply: WorkerReply;
    try {
        await ready;
        reply = fitsMessage(request) ? await handle(request) : failed('The request is too large for the owner module.');
    } catch (error: unknown) {
        reply = failed(error);
    }
    const message: ReplyMessage = { id, reply };
    self.postMessage(message);
}

self.addEventListener('message', (event: MessageEvent<unknown>) => {
    const message = decodeRequestMessage(event.data);
    if (message !== null) {
        queue = queue.then(async () => respond(message));
    }
});
