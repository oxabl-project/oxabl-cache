// The owner worker: the only code that calls the WebAssembly build. It imports no package.
import init, { generatePassphrase } from '../wasm/oxabl_cache_web_crypto.js';
import { decodeRequestMessage, type ReplyMessage, type WorkerReply } from './messages';

// The listener is added before the module is ready, so no message sent early is lost.
const ready = init();

function failed(error: unknown): WorkerReply {
    return { kind: 'failed', message: String(error).slice(0, 200) };
}

async function respond(id: number): Promise<void> {
    let reply: WorkerReply;
    try {
        await ready;
        // Only the word count leaves the worker: the passphrase itself stays in WebAssembly memory.
        reply = { kind: 'passphrase', words: generatePassphrase().split('-').length };
    } catch (error: unknown) {
        reply = failed(error);
    }
    const message: ReplyMessage = { id, reply };
    self.postMessage(message);
}

self.addEventListener('message', (event: MessageEvent<unknown>) => {
    const message = decodeRequestMessage(event.data);
    if (message !== null) {
        void respond(message.id);
    }
});
