import { createHash, randomBytes } from 'node:crypto';
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';

/**
 * A GitHub for the browser tests, at the address `GITHUB_URL` names: the authorization page signs
 * the person in at once and sends the browser back with a code, and the token endpoint trades the
 * code only for the PKCE verifier of its challenge, as GitHub does.
 */
export interface FakeGitHub {
    readonly url: string;
    /** Every code the authorization page gave out, to look for in what the app sends back. */
    readonly codes: readonly string[];
    /** The person the next sign-in is. */
    readonly signInAs: (person: GitHubPerson) => void;
    readonly stop: () => Promise<void>;
}

export interface GitHubPerson {
    readonly id: number;
    readonly login: string;
    readonly email: string;
    readonly verified: boolean;
}

interface Pending {
    readonly challenge: string;
    readonly person: GitHubPerson;
}

function send(response: ServerResponse, status: number, body: unknown): void {
    response.writeHead(status, { 'content-type': 'application/json' });
    response.end(JSON.stringify(body));
}

async function formOf(request: IncomingMessage): Promise<URLSearchParams> {
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
        chunks.push(chunk as Buffer);
    }
    return new URLSearchParams(Buffer.concat(chunks).toString('utf8'));
}

export async function startGitHub(clientId: string, clientSecret: string): Promise<FakeGitHub> {
    const codes: string[] = [];
    const pending = new Map<string, Pending>();
    const tokens = new Map<string, GitHubPerson>();
    let person: GitHubPerson = { id: 1, login: 'nobody', email: 'nobody@example.test', verified: true };

    const server = createServer((request, response) => {
        const url = new URL(request.url ?? '/', 'http://github.test');
        void (async () => {
            if (request.method === 'GET' && url.pathname === '/login/oauth/authorize') {
                const redirect = url.searchParams.get('redirect_uri') ?? '';
                const challenge = url.searchParams.get('code_challenge') ?? '';
                if (url.searchParams.get('client_id') !== clientId || challenge === '') {
                    send(response, 400, { error: 'bad_request' });
                    return;
                }
                const code = `gh-code-${randomBytes(16).toString('hex')}`;
                codes.push(code);
                pending.set(code, { challenge, person });
                const back = new URL(redirect);
                back.searchParams.set('code', code);
                back.searchParams.set('state', url.searchParams.get('state') ?? '');
                response.writeHead(302, { location: back.toString() });
                response.end();
                return;
            }
            if (request.method === 'POST' && url.pathname === '/login/oauth/access_token') {
                const form = await formOf(request);
                const code = form.get('code') ?? '';
                const verifier = form.get('code_verifier') ?? '';
                const waiting = pending.get(code);
                pending.delete(code);
                const proven =
                    waiting !== undefined &&
                    createHash('sha256').update(verifier).digest('base64url') === waiting.challenge;
                if (!proven || form.get('client_secret') !== clientSecret) {
                    send(response, 400, { error: 'bad_verification_code' });
                    return;
                }
                const token = `gho_${randomBytes(16).toString('hex')}`;
                tokens.set(token, waiting.person);
                send(response, 200, { access_token: token, token_type: 'bearer', scope: 'read:user,user:email' });
                return;
            }
            const signedIn = tokens.get((request.headers.authorization ?? '').replace(/^Bearer /u, ''));
            if (signedIn !== undefined && url.pathname === '/api/v3/user') {
                send(response, 200, { id: signedIn.id, login: signedIn.login, name: signedIn.login });
                return;
            }
            if (signedIn !== undefined && url.pathname === '/api/v3/user/emails') {
                send(response, 200, [{ email: signedIn.email, primary: true, verified: signedIn.verified }]);
                return;
            }
            send(response, 404, { message: 'Not Found' });
        })();
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    const address = server.address();
    const port = typeof address === 'object' && address !== null ? address.port : 0;

    return {
        url: `http://127.0.0.1:${String(port)}`,
        codes,
        signInAs: (next) => {
            person = next;
        },
        stop: () => new Promise((resolve) => server.close(() => resolve())),
    };
}
