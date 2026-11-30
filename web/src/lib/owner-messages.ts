// The messages between the page and the owner worker, and the decoders of what the WebAssembly
// build returns as JSON. The worker and the page both import this file, so neither side reads a
// message any other way.
import {
  arrayOf,
  asObject,
  bytes,
  type Decoder,
  field,
  oneOf,
  optional,
  parseJson,
  string,
  wholeNumber,
} from "./decode.ts";
import { OWNER_MESSAGE_BYTES_MAX } from "./limits.ts";
import { err, ok, type Result } from "./result.ts";

export type JoiningRole = "reader" | "developer";

export interface ChosenRole {
  readonly id: string;
  readonly role: JoiningRole;
}

export type WorkerRequest =
  | { readonly kind: "open"; readonly sealed: Uint8Array; readonly passphrase: string }
  | { readonly kind: "lock" }
  | { readonly kind: "verifyRoster"; readonly roster: Uint8Array }
  | {
      readonly kind: "approve";
      readonly roster: Uint8Array;
      readonly jwks: Uint8Array;
      /** The server's request list as JSON text, forwarded unread. */
      readonly requests: string;
      readonly chosen: readonly ChosenRole[];
      readonly nowSeconds: number;
    }
  | { readonly kind: "advance"; readonly version: number };

export interface RequestMessage {
  readonly id: number;
  readonly request: WorkerRequest;
}

/** What the worker answers. The JSON texts are what the WebAssembly build returned. */
export type WorkerReply =
  | { readonly kind: "vault"; readonly summary: string }
  | { readonly kind: "locked" }
  | { readonly kind: "roster"; readonly description: string }
  | {
      readonly kind: "approved";
      readonly outcomes: string;
      readonly roster: Uint8Array | null;
      readonly version: number | null;
    }
  | { readonly kind: "advanced"; readonly vault: Uint8Array }
  | { readonly kind: "failed"; readonly message: string };

export interface ReplyMessage {
  readonly id: number;
  readonly reply: WorkerReply;
}

export interface VaultSummary {
  readonly cache: string;
  readonly signingKey: string;
  readonly issuer: string | null;
}

export interface RosterMember {
  readonly label: string;
  readonly role: string;
}

export interface RosterSummary {
  readonly version: number;
  readonly members: readonly RosterMember[];
}

export type Decision = "approved" | "waiting" | "rejected";

export interface JoinOutcome {
  readonly id: string;
  readonly label: string;
  readonly decision: Decision;
  readonly role: string | null;
  readonly reason: string | null;
}

type Decoded<T> = ReturnType<Decoder<T>>;

/** The size of a request's payload; a message above `OWNER_MESSAGE_BYTES_MAX` is refused. */
export function requestBytes(request: WorkerRequest): number {
  if (request.kind === "open") {
    return request.sealed.length + request.passphrase.length;
  }
  if (request.kind === "verifyRoster") {
    return request.roster.length;
  }
  if (request.kind === "approve") {
    return request.roster.length + request.jwks.length + request.requests.length;
  }
  return 0;
}

export function fitsMessage(request: WorkerRequest): boolean {
  return requestBytes(request) <= OWNER_MESSAGE_BYTES_MAX;
}

const chosenRole: Decoder<ChosenRole> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", string, path);
  const role = field(source.value, "role", oneOf(["reader", "developer"]), path);
  if (!id.ok) {
    return id;
  }
  return role.ok ? ok({ id: id.value, role: role.value }) : role;
};

function approveOf(source: object, path: string): Decoded<WorkerRequest> {
  const roster = field(source, "roster", bytes, path);
  const jwks = field(source, "jwks", bytes, path);
  const requests = field(source, "requests", string, path);
  const chosen = field(source, "chosen", arrayOf(chosenRole), path);
  const nowSeconds = field(source, "nowSeconds", wholeNumber, path);
  if (!roster.ok) {
    return roster;
  }
  if (!jwks.ok) {
    return jwks;
  }
  if (!requests.ok) {
    return requests;
  }
  if (!chosen.ok) {
    return chosen;
  }
  if (!nowSeconds.ok) {
    return nowSeconds;
  }
  return ok({
    kind: "approve",
    roster: roster.value,
    jwks: jwks.value,
    requests: requests.value,
    chosen: chosen.value,
    nowSeconds: nowSeconds.value,
  });
}

function requestOf(
  kind: WorkerRequest["kind"],
  source: object,
  path: string,
): Decoded<WorkerRequest> {
  if (kind === "lock") {
    return ok({ kind });
  }
  if (kind === "open") {
    const sealed = field(source, "sealed", bytes, path);
    const passphrase = field(source, "passphrase", string, path);
    if (!sealed.ok) {
      return sealed;
    }
    return passphrase.ok
      ? ok({ kind, sealed: sealed.value, passphrase: passphrase.value })
      : passphrase;
  }
  if (kind === "verifyRoster") {
    const roster = field(source, "roster", bytes, path);
    return roster.ok ? ok({ kind, roster: roster.value }) : roster;
  }
  if (kind === "advance") {
    const version = field(source, "version", wholeNumber, path);
    return version.ok ? ok({ kind, version: version.value }) : version;
  }
  return approveOf(source, path);
}

export const decodeRequestMessage: Decoder<RequestMessage> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", wholeNumber, path);
  const envelope = field(source.value, "request", asObject, path);
  if (!id.ok) {
    return id;
  }
  if (!envelope.ok) {
    return envelope;
  }
  const kind = field(
    envelope.value,
    "kind",
    oneOf(["open", "lock", "verifyRoster", "approve", "advance"]),
    `${path}.request`,
  );
  if (!kind.ok) {
    return kind;
  }
  const request = requestOf(kind.value, envelope.value, `${path}.request`);
  return request.ok ? ok({ id: id.value, request: request.value }) : request;
};

function replyOf(kind: WorkerReply["kind"], source: object, path: string): Decoded<WorkerReply> {
  if (kind === "locked") {
    return ok({ kind });
  }
  if (kind === "advanced") {
    const vault = field(source, "vault", bytes, path);
    return vault.ok ? ok({ kind, vault: vault.value }) : vault;
  }
  if (kind === "failed") {
    const message = field(source, "message", string, path);
    return message.ok ? ok({ kind, message: message.value }) : message;
  }
  if (kind === "vault") {
    const summary = field(source, "summary", string, path);
    return summary.ok ? ok({ kind, summary: summary.value }) : summary;
  }
  if (kind === "roster") {
    const description = field(source, "description", string, path);
    return description.ok ? ok({ kind, description: description.value }) : description;
  }
  const outcomes = field(source, "outcomes", string, path);
  const roster = field(source, "roster", optional(bytes), path);
  const version = field(source, "version", optional(wholeNumber), path);
  if (!outcomes.ok) {
    return outcomes;
  }
  if (!roster.ok) {
    return roster;
  }
  return version.ok
    ? ok({
        kind: "approved",
        outcomes: outcomes.value,
        roster: roster.value,
        version: version.value,
      })
    : version;
}

export const decodeReplyMessage: Decoder<ReplyMessage> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", wholeNumber, path);
  const envelope = field(source.value, "reply", asObject, path);
  if (!id.ok) {
    return id;
  }
  if (!envelope.ok) {
    return envelope;
  }
  const kind = field(
    envelope.value,
    "kind",
    oneOf(["vault", "locked", "roster", "approved", "advanced", "failed"]),
    `${path}.reply`,
  );
  if (!kind.ok) {
    return kind;
  }
  const reply = replyOf(kind.value, envelope.value, `${path}.reply`);
  return reply.ok ? ok({ id: id.value, reply: reply.value }) : reply;
};

/** Decodes the JSON text the WebAssembly build returned. */
function fromJson<T>(text: string, decoder: Decoder<T>): Result<T, string> {
  const json = parseJson(text);
  if (!json.ok) {
    return err("the owner module returned text that is not JSON");
  }
  const decoded = decoder(json.value, "$");
  return decoded.ok ? decoded : err(`the owner module's answer is not what was expected`);
}

const vaultSummary: Decoder<VaultSummary> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const cache = field(source.value, "cache", string, path);
  const signingKey = field(source.value, "signing_key", string, path);
  const issuer = field(source.value, "issuer", optional(string), path);
  if (!cache.ok) {
    return cache;
  }
  if (!signingKey.ok) {
    return signingKey;
  }
  return issuer.ok
    ? ok({ cache: cache.value, signingKey: signingKey.value, issuer: issuer.value })
    : issuer;
};

const rosterMember: Decoder<RosterMember> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const label = field(source.value, "label", string, path);
  const role = field(source.value, "role", string, path);
  if (!label.ok) {
    return label;
  }
  return role.ok ? ok({ label: label.value, role: role.value }) : role;
};

const rosterSummary: Decoder<RosterSummary> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const version = field(source.value, "version", wholeNumber, path);
  const members = field(source.value, "members", arrayOf(rosterMember), path);
  if (!version.ok) {
    return version;
  }
  return members.ok ? ok({ version: version.value, members: members.value }) : members;
};

const joinOutcome: Decoder<JoinOutcome> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", string, path);
  const label = field(source.value, "label", string, path);
  const decision = field(
    source.value,
    "decision",
    oneOf(["approved", "waiting", "rejected"]),
    path,
  );
  const role = field(source.value, "role", optional(string), path);
  const reason = field(source.value, "reason", optional(string), path);
  if (!id.ok) {
    return id;
  }
  if (!label.ok) {
    return label;
  }
  if (!decision.ok) {
    return decision;
  }
  if (!role.ok) {
    return role;
  }
  return reason.ok
    ? ok({
        id: id.value,
        label: label.value,
        decision: decision.value,
        role: role.value,
        reason: reason.value,
      })
    : reason;
};

export function readVaultSummary(text: string): Result<VaultSummary, string> {
  return fromJson(text, vaultSummary);
}

export function readRosterSummary(text: string): Result<RosterSummary, string> {
  return fromJson(text, rosterSummary);
}

export function readOutcomes(text: string): Result<readonly JoinOutcome[], string> {
  return fromJson(text, arrayOf(joinOutcome));
}
