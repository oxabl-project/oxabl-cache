import { useEffect, useState } from 'react';
import { startOwnerWorker, type OwnerWorker } from '../owner/client';
import type { WorkerReply } from '../owner/messages';

/** Starts the owner worker and shows its answer to one request. */
export default function OwnerPanel() {
    const [reply, setReply] = useState<WorkerReply | null>(null);

    useEffect(() => {
        let current = true;
        let worker: OwnerWorker;
        try {
            worker = startOwnerWorker();
        } catch (error) {
            setReply({ kind: 'failed', message: String(error) });
            return;
        }
        void worker.call({ kind: 'generatePassphrase' }).then((answer) => {
            if (current) {
                setReply(answer);
            }
        });
        return () => {
            current = false;
            worker.close();
        };
    }, []);

    return (
        <section aria-labelledby="owner-module" className="flex flex-col gap-2 border-t pt-6">
            <h2 id="owner-module" className="text-body font-medium">
                Owner module
            </h2>
            <p role="status" className="text-code">
                {reply === null && 'Starting.'}
                {reply?.kind === 'passphrase' && `Ready: the module drew a passphrase of ${reply.words} words.`}
                {reply?.kind === 'failed' && `Failed: ${reply.message}`}
            </p>
        </section>
    );
}
