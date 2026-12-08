import { request as send, createServer, type IncomingMessage, type ServerResponse } from 'node:http';

/**
 * A pass-through in front of the cache server that refuses the app's writes of grants while
 * `refuseGrants` holds, as a server that is down for a moment would. The browser cannot reach the
 * app's calls to the cache server, so a test that needs one to fail starts its own app against
 * this address.
 */
export interface RefusingProxy {
    readonly url: string;
    readonly refuseGrants: (refuse: boolean) => void;
    /** How many grant writes were refused. */
    readonly refused: () => number;
    readonly stop: () => Promise<void>;
}

const REFUSAL = JSON.stringify({ error: { code: 'unavailable', message: 'unavailable', retryable: false } });

export async function startRefusingProxy(target: string): Promise<RefusingProxy> {
    const upstream = new URL(target);
    let refuse = false;
    let count = 0;

    const forward = (incoming: IncomingMessage, outgoing: ServerResponse): void => {
        const onward = send(
            {
                host: upstream.hostname,
                port: upstream.port,
                method: incoming.method,
                path: incoming.url,
                headers: incoming.headers,
            },
            (answer) => {
                answer.on('error', () => outgoing.destroy());
                outgoing.writeHead(answer.statusCode ?? 502, answer.headers);
                answer.pipe(outgoing);
            },
        );
        onward.on('error', () => {
            if (outgoing.headersSent) {
                outgoing.destroy();
            } else {
                outgoing.writeHead(502).end();
            }
        });
        incoming.on('error', () => onward.destroy());
        incoming.pipe(onward);
    };

    const server = createServer((incoming, outgoing) => {
        if (refuse && incoming.method === 'PUT' && incoming.url?.split('?')[0] === '/v1/tenant/grants') {
            count += 1;
            incoming.resume();
            outgoing.writeHead(503, { 'content-type': 'application/json' }).end(REFUSAL);
            return;
        }
        forward(incoming, outgoing);
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    const address = server.address();
    const port = typeof address === 'object' && address !== null ? address.port : 0;

    return {
        url: `http://127.0.0.1:${String(port)}`,
        refuseGrants: (value) => {
            refuse = value;
        },
        refused: () => count,
        stop: async () => {
            server.closeAllConnections();
            await new Promise<void>((resolve) => server.close(() => resolve()));
        },
    };
}
