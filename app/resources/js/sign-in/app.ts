import { objectOf, parseJson, stringField } from './decode';
import { REQUEST_TIMEOUT_MS, RESPONSE_BYTES_MAX } from './limits';
import { fail, ok, type Result, type SignInError } from './result';

/** The CSRF token the app left in its `XSRF-TOKEN` cookie, as Inertia's own requests send it. */
function csrfToken(): string {
    const cookie = document.cookie.split('; ').find((entry) => entry.startsWith('XSRF-TOKEN='));
    return cookie === undefined ? '' : decodeURIComponent(cookie.slice('XSRF-TOKEN='.length));
}

/**
 * Posts JSON to one of the app's own routes, with the session cookie and the CSRF token, and
 * returns the JSON object it answers. A refusal carries the app's own words in `message`.
 */
export async function postToApp(
    path: string,
    body: Readonly<Record<string, unknown>>,
): Promise<Result<Readonly<Record<string, unknown>>, SignInError>> {
    let response: Response;
    try {
        response = await fetch(path, {
            method: 'POST',
            headers: {
                accept: 'application/json',
                'content-type': 'application/json',
                'x-xsrf-token': csrfToken(),
            },
            body: JSON.stringify(body),
            cache: 'no-store',
            credentials: 'same-origin',
            signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
        });
    } catch {
        return fail('The app did not answer.');
    }
    const text = await response.text();
    const answer = text.length > RESPONSE_BYTES_MAX ? null : objectOf(parseJson(text));
    if (!response.ok) {
        return fail(stringField(answer, 'message') ?? `The app answered ${String(response.status)}.`);
    }
    return answer === null ? fail("The app's answer is not a JSON object.") : ok(answer);
}
