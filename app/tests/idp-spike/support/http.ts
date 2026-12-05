import { request } from 'node:https';

export interface Answer {
    readonly status: number;
    readonly body: string;
    readonly headers: Record<string, string | string[] | undefined>;
}

/**
 * One HTTPS call to the provider published on `127.0.0.1:port`, trusting the test authority and
 * naming `host` in the TLS handshake and the request.
 */
export function httpsCall(
    ca: Buffer,
    host: string,
    port: number,
    method: string,
    path: string,
    headers: Record<string, string>,
    body?: string,
): Promise<Answer> {
    return new Promise((resolve, reject) => {
        const outgoing = request(
            { host: '127.0.0.1', port, servername: host, ca, method, path, headers: { host, ...headers } },
            (answer) => {
                const chunks: Buffer[] = [];
                answer.on('data', (chunk: Buffer) => chunks.push(chunk));
                answer.on('end', () =>
                    resolve({
                        status: answer.statusCode ?? 0,
                        body: Buffer.concat(chunks).toString('utf8'),
                        headers: answer.headers,
                    }),
                );
            },
        );
        outgoing.on('error', reject);
        outgoing.end(body);
    });
}
