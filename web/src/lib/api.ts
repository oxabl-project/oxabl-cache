import { assert } from "./assert.ts";
import { asObject, type Decoder, describeDecodeError, field, parseJson, string } from "./decode.ts";
import { REQUEST_TIMEOUT_MS, RESPONSE_BYTES_MAX } from "./limits.ts";
import { err, ok, type Result } from "./result.ts";

/** Why a call to the cache server gave no value. */
export type ApiFailure =
  | { readonly kind: "unauthenticated" }
  | { readonly kind: "forbidden" }
  | { readonly kind: "not_found" }
  | { readonly kind: "server"; readonly status: number; readonly message: string }
  | { readonly kind: "network" }
  | { readonly kind: "malformed"; readonly detail: string };

export interface ApiOptions {
  readonly origin: string;
  readonly token: string | null;
  /** Called once for each 401, before the failure is returned. */
  readonly onUnauthenticated?: () => void;
}

export interface Api {
  get: <T>(path: string, decoder: Decoder<T>) => Promise<Result<T, ApiFailure>>;
  post: <T>(path: string, body: unknown, decoder: Decoder<T>) => Promise<Result<T, ApiFailure>>;
  put: <T>(path: string, body: unknown, decoder: Decoder<T>) => Promise<Result<T, ApiFailure>>;
  /** Sends DELETE; `body` may be `undefined` for a route that takes none. */
  remove: <T>(path: string, body: unknown, decoder: Decoder<T>) => Promise<Result<T, ApiFailure>>;
  deleteSession: () => Promise<Result<null, ApiFailure>>;
}

export function describeFailure(failure: ApiFailure): string {
  if (failure.kind === "unauthenticated") {
    return "The session is no longer valid.";
  }
  if (failure.kind === "forbidden") {
    return "This account may not read this.";
  }
  if (failure.kind === "not_found") {
    return "The server does not have this.";
  }
  if (failure.kind === "network") {
    return "The server did not answer.";
  }
  if (failure.kind === "server") {
    return `The server answered ${String(failure.status)}: ${failure.message}`;
  }
  return `The server's answer has an unexpected shape (${failure.detail}).`;
}

async function readBounded(response: Response): Promise<Result<string, ApiFailure>> {
  const text = await response.text();
  if (text.length > RESPONSE_BYTES_MAX) {
    return err({ kind: "malformed", detail: "the response is too large" });
  }
  return ok(text);
}

async function errorMessage(response: Response): Promise<string> {
  const text = await readBounded(response);
  if (!text.ok) {
    return "an oversized error";
  }
  const json = parseJson(text.value);
  if (!json.ok) {
    return response.statusText;
  }
  const envelope = asObject(json.value, "$");
  const body = envelope.ok ? field(envelope.value, "error", asObject, "$") : envelope;
  const message = body.ok ? field(body.value, "message", string, "$.error") : body;
  return message.ok ? message.value : response.statusText;
}

function failureOf(status: number, message: string): ApiFailure {
  if (status === 401) {
    return { kind: "unauthenticated" };
  }
  if (status === 403) {
    return { kind: "forbidden" };
  }
  if (status === 404) {
    return { kind: "not_found" };
  }
  return { kind: "server", status, message };
}

async function decodeBody<T>(
  response: Response,
  decoder: Decoder<T>,
): Promise<Result<T, ApiFailure>> {
  const text = await readBounded(response);
  if (!text.ok) {
    return text;
  }
  const json = parseJson(text.value);
  if (!json.ok) {
    return err({ kind: "malformed", detail: describeDecodeError(json.error) });
  }
  const decoded = decoder(json.value, "$");
  return decoded.ok
    ? decoded
    : err({ kind: "malformed", detail: describeDecodeError(decoded.error) });
}

function decodeEmpty<T>(decoder: Decoder<T>): Result<T, ApiFailure> {
  const decoded = decoder(null, "$");
  return decoded.ok
    ? decoded
    : err({ kind: "malformed", detail: describeDecodeError(decoded.error) });
}

/** Sends one request; never retries, so a failed read shows as a failure the person can retry. */
async function send<T>(
  options: ApiOptions,
  method: string,
  path: string,
  body: unknown,
  decoder: Decoder<T>,
): Promise<Result<T, ApiFailure>> {
  assert(path.startsWith("/v1/"), "an API path starts with /v1/");
  const headers = new Headers({ accept: "application/json" });
  if (options.token !== null) {
    headers.set("authorization", `Bearer ${options.token}`);
  }
  if (body !== undefined) {
    headers.set("content-type", "application/json");
  }
  const init: RequestInit = {
    method,
    headers,
    cache: "no-store",
    credentials: "omit",
    referrerPolicy: "no-referrer",
    signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
  };
  if (body !== undefined) {
    init.body = JSON.stringify(body);
  }
  let response: Response;
  try {
    response = await fetch(new URL(path, options.origin), init);
  } catch {
    return err({ kind: "network" });
  }
  if (response.status === 204) {
    return decodeEmpty(decoder);
  }
  if (response.ok) {
    return decodeBody(response, decoder);
  }
  if (response.status === 401) {
    options.onUnauthenticated?.();
  }
  return err(failureOf(response.status, await errorMessage(response)));
}

/** Decodes an answer with no body. */
export const nothing: Decoder<null> = () => ok(null);

export function createApi(options: ApiOptions): Api {
  return {
    get: async (path, decoder) => send(options, "GET", path, undefined, decoder),
    post: async (path, body, decoder) => send(options, "POST", path, body, decoder),
    put: async (path, body, decoder) => send(options, "PUT", path, body, decoder),
    remove: async (path, body, decoder) => send(options, "DELETE", path, body, decoder),
    deleteSession: async () => send(options, "DELETE", "/v1/auth/session", undefined, nothing),
  };
}
