import { arrayOf, asObject, type Decoder, field, listIn, string, wholeNumber } from "./decode.ts";
import { cacheId } from "./ids.ts";
import { GRANTS_MAX, OWNER_MESSAGE_BYTES_MAX } from "./limits.ts";
import { decodeGrants, type Grant } from "./protocol.ts";
import { err, ok, type Result } from "./result.ts";

/** The issuer people sign in with, as `GET /v1/tenant/sign-in` reports it. */
export interface SignInIssuer {
  readonly issuer: string;
  readonly clientId: string;
}

/** An access policy as the server lists it. The server never returns the claim value. */
export interface AccessPolicy {
  readonly name: string;
  readonly issuer: string;
  readonly claim: string;
  readonly grants: readonly Grant[];
  readonly createdAtSeconds: number;
}

/**
 * A pending join request. The server also sends the person's raw ID token; this type has no
 * field for it and the decoder never reads it, so the page never holds or shows it.
 */
export interface JoinRequest {
  readonly id: string;
  readonly label: string;
  readonly descriptor: string;
  readonly createdAtSeconds: number;
}

type Decoded<T> = ReturnType<Decoder<T>>;

export const decodeSignInIssuer: Decoder<SignInIssuer> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const issuer = field(source.value, "issuer", string, path);
  const clientId = field(source.value, "client_id", string, path);
  if (!issuer.ok) {
    return issuer;
  }
  if (!clientId.ok) {
    return clientId;
  }
  return ok({ issuer: issuer.value, clientId: clientId.value });
};

function accessPolicyOf(value: unknown, path: string): Decoded<AccessPolicy> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const name = field(source.value, "name", string, path);
  const issuer = field(source.value, "issuer", string, path);
  const claim = field(source.value, "claim", string, path);
  const grants = field(source.value, "grants", decodeGrants, path);
  const createdAtSeconds = field(source.value, "created_at", wholeNumber, path);
  if (!name.ok) {
    return name;
  }
  if (!issuer.ok) {
    return issuer;
  }
  if (!claim.ok) {
    return claim;
  }
  if (!grants.ok) {
    return grants;
  }
  if (!createdAtSeconds.ok) {
    return createdAtSeconds;
  }
  return ok({
    name: name.value,
    issuer: issuer.value,
    claim: claim.value,
    grants: grants.value,
    createdAtSeconds: createdAtSeconds.value,
  });
}

export const decodeAccessPolicies = listIn("policies", accessPolicyOf);

/** The answer to creating a policy: its name, nothing more. */
export const decodeCreatedPolicy: Decoder<string> = (value, path) => {
  const source = asObject(value, path);
  return source.ok ? field(source.value, "name", string, path) : source;
};

function joinRequestOf(value: unknown, path: string): Decoded<JoinRequest> {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const id = field(source.value, "id", string, path);
  const label = field(source.value, "label", string, path);
  const descriptor = field(source.value, "descriptor", string, path);
  const createdAtSeconds = field(source.value, "created_at", wholeNumber, path);
  if (!id.ok) {
    return id;
  }
  if (!label.ok) {
    return label;
  }
  if (!descriptor.ok) {
    return descriptor;
  }
  if (!createdAtSeconds.ok) {
    return createdAtSeconds;
  }
  return ok({
    id: id.value,
    label: label.value,
    descriptor: descriptor.value,
    createdAtSeconds: createdAtSeconds.value,
  });
}

export const decodeJoinRequests = listIn("requests", joinRequestOf);

const NAME_BYTES_MAX = 128;
const CLAIM_BYTES_MAX = 128;
const VALUE_BYTES_MAX = 512;

export interface PolicyInput {
  readonly name: string;
  readonly issuer: string;
  readonly claim: string;
  readonly value: string;
  readonly grants: readonly { readonly cache: string; readonly writePersonal: boolean }[];
}

/** The body of `POST /v1/tenant/access-policies`. */
export interface NewPolicy {
  readonly name: string;
  readonly issuer: string;
  readonly claim: string;
  readonly value: string;
  readonly grants: readonly { readonly cache: string; readonly scopes: readonly string[] }[];
}

const CONTROL = /\p{Cc}/u;
const ASCII_GRAPHIC = /^[!-~]+$/u;

function byteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

/**
 * Checks a policy form with the limits the server states. The server stays the authority: this
 * saves a round trip and names every problem at once.
 */
export function validatePolicy(input: PolicyInput): Result<NewPolicy, readonly string[]> {
  const problems: string[] = [];
  if (input.name === "" || byteLength(input.name) > NAME_BYTES_MAX || CONTROL.test(input.name)) {
    problems.push("The name is 1 to 128 printable characters.");
  }
  if (input.issuer === "") {
    problems.push("Pick an issuer.");
  }
  if (
    input.claim.length === 0 ||
    input.claim.length > CLAIM_BYTES_MAX ||
    !ASCII_GRAPHIC.test(input.claim)
  ) {
    problems.push("The claim is 1 to 128 printable ASCII characters.");
  }
  if (input.value === "" || byteLength(input.value) > VALUE_BYTES_MAX) {
    problems.push("The value is 1 to 512 bytes.");
  }
  if (input.grants.length === 0) {
    problems.push("Grant read on at least one cache.");
  }
  if (
    input.grants.length > GRANTS_MAX ||
    input.grants.some((grant) => !cacheId(grant.cache, "$").ok)
  ) {
    problems.push("A grant names a cache that is not a cache id.");
  }
  if (problems.length > 0) {
    return err(problems);
  }
  return ok({
    name: input.name,
    issuer: input.issuer,
    claim: input.claim,
    value: input.value,
    grants: input.grants.map((grant) => ({
      cache: grant.cache,
      scopes: grant.writePersonal ? ["read", "write:personal"] : ["read"],
    })),
  });
}

/** The pending requests to show, and the server's list as JSON text for the owner worker. */
export interface JoinBatch {
  readonly requests: readonly JoinRequest[];
  /** Forwarded unread to the worker, which verifies each ID token. The page never parses it. */
  readonly forwarded: string;
}

export const decodeJoinBatch: Decoder<JoinBatch> = (value, path) => {
  const source = asObject(value, path);
  if (!source.ok) {
    return source;
  }
  const requests = field(source.value, "requests", arrayOf(joinRequestOf), path);
  if (!requests.ok) {
    return requests;
  }
  const raw: unknown = Reflect.get(source.value, "requests");
  const forwarded = JSON.stringify(raw);
  if (forwarded.length > OWNER_MESSAGE_BYTES_MAX) {
    return err({ path: `${path}.requests`, expected: "a list the owner module can read" });
  }
  return ok({ requests: requests.value, forwarded });
};
