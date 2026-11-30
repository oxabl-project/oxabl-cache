// Approving join requests in the browser, as `oxabl-cache approve` does: read the roster and the
// requests, check each sign-in against the issuer the vault pins, sign the next roster in the
// owner worker, publish it, mark the requests, and save the vault with its raised mark.
import { decodeJoinBatch, type JoinBatch, type JoinRequest } from "./access.ts";
import { type Api, type ApiFailure, describeFailure, nothing } from "./api.ts";
import { assert } from "./assert.ts";
import { fetchIssuerKeys } from "./issuer-keys.ts";
import { ROSTER_ATTEMPTS_MAX, ROSTER_BYTES_MAX } from "./limits.ts";
import type { ChosenRole, JoinOutcome } from "./owner-messages.ts";
import type { Approval, OwnerWorker } from "./owner-worker.ts";
import { err, ok, type Result } from "./result.ts";
import { putVault } from "./vault-api.ts";

export interface PassInput {
  readonly api: Api;
  readonly worker: OwnerWorker;
  readonly cacheId: string;
  /** The issuer the vault pins. */
  readonly issuer: string;
  readonly nowSeconds: () => number;
}

export interface ReviewedRequest {
  readonly request: JoinRequest;
  /** What the owner's own check found; `null` when the check could not run. */
  readonly outcome: JoinOutcome | null;
}

export interface Review {
  readonly rosterVersion: number;
  readonly requests: readonly ReviewedRequest[];
  readonly keys: Uint8Array | null;
  /** Why the requests could not be checked, when they could not. */
  readonly problem: string | null;
}

export interface PassReport {
  readonly added: readonly string[];
  readonly rejected: number;
  readonly rosterVersion: number | null;
  readonly problems: readonly string[];
  readonly vaultVersion: number;
}

export const ROSTER_REFUSED =
  "The roster the server holds is not signed by this cache's owner key, or is older than one this vault has seen. The dashboard refused it and changed nothing.";
export const STALE_TWICE =
  "Another owner published a roster twice while this one was being prepared. Nothing was added. Reload and try again.";

const rosterPath = (cacheId: string): string => `/v1/caches/${cacheId}/roster`;

interface Fresh {
  readonly roster: Uint8Array;
  readonly rosterVersion: number;
  readonly batch: JoinBatch;
}

function failureText(failure: ApiFailure, notFound: string): string {
  return failure.kind === "not_found" ? notFound : describeFailure(failure);
}

/** Reads the roster and the pending requests, and refuses a roster the vault does not trust. */
async function readFresh(input: PassInput): Promise<Result<Fresh, string>> {
  const [roster, batch] = await Promise.all([
    input.api.getBytes(rosterPath(input.cacheId), ROSTER_BYTES_MAX),
    input.api.get(`/v1/caches/${input.cacheId}/join-requests`, decodeJoinBatch),
  ]);
  if (!roster.ok) {
    return err(failureText(roster.error, "The cache has no roster yet."));
  }
  if (!batch.ok) {
    return err(failureText(batch.error, "The server has no join requests for this cache."));
  }
  const verified = await input.worker.verifyRoster(roster.value);
  if (!verified.ok) {
    return err(ROSTER_REFUSED);
  }
  return ok({ roster: roster.value, rosterVersion: verified.value.version, batch: batch.value });
}

function unchecked(requests: readonly JoinRequest[]): readonly ReviewedRequest[] {
  return requests.map((request) => ({ request, outcome: null }));
}

function reviewOf(
  rosterVersion: number,
  requests: readonly ReviewedRequest[],
  checked: { keys: Uint8Array | null; problem: string | null },
): Review {
  return { rosterVersion, requests, keys: checked.keys, problem: checked.problem };
}

/** Checks every pending request without changing anything: a dry run in the owner worker. */
export async function loadReview(input: PassInput): Promise<Result<Review, string>> {
  const fresh = await readFresh(input);
  if (!fresh.ok) {
    return fresh;
  }
  const { rosterVersion, batch } = fresh.value;
  if (batch.requests.length === 0) {
    return ok(reviewOf(rosterVersion, [], { keys: null, problem: null }));
  }
  const keys = await fetchIssuerKeys(input.issuer);
  if (!keys.ok) {
    const problem = { keys: null, problem: keys.error };
    return ok(reviewOf(rosterVersion, unchecked(batch.requests), problem));
  }
  const dry = await input.worker.approve({
    roster: fresh.value.roster,
    jwks: keys.value,
    requests: batch.forwarded,
    chosen: [],
    nowSeconds: input.nowSeconds(),
  });
  if (!dry.ok) {
    const problem = { keys: null, problem: dry.error };
    return ok(reviewOf(rosterVersion, unchecked(batch.requests), problem));
  }
  const outcomes = new Map(dry.value.outcomes.map((outcome) => [outcome.id, outcome]));
  const requests = batch.requests.map((request) => ({
    request,
    outcome: outcomes.get(request.id) ?? null,
  }));
  return ok(reviewOf(rosterVersion, requests, { keys: keys.value, problem: null }));
}

interface Published {
  readonly approval: Approval;
  readonly published: boolean;
}

function isStale(failure: ApiFailure): boolean {
  return failure.kind === "server" && (failure.status === 409 || failure.status === 412);
}

interface Pass {
  readonly keys: Uint8Array;
  readonly chosen: readonly ChosenRole[];
}

/**
 * Signs and publishes the next roster. A stale `If-Match` means another owner published first:
 * everything is read again and the pass runs once more, and a second miss stops.
 */
async function publish(
  input: PassInput,
  pass: Pass,
  attemptsLeft: number,
): Promise<Result<Published, string>> {
  assert(attemptsLeft >= 1 && attemptsLeft <= ROSTER_ATTEMPTS_MAX, "the attempts stay bounded");
  const fresh = await readFresh(input);
  if (!fresh.ok) {
    return fresh;
  }
  const approval = await input.worker.approve({
    roster: fresh.value.roster,
    jwks: pass.keys,
    requests: fresh.value.batch.forwarded,
    chosen: pass.chosen,
    nowSeconds: input.nowSeconds(),
  });
  if (!approval.ok) {
    return approval;
  }
  const { roster } = approval.value;
  if (roster === null) {
    return ok({ approval: approval.value, published: false });
  }
  const put = await input.api.putBytes(
    rosterPath(input.cacheId),
    roster,
    fresh.value.rosterVersion,
  );
  if (put.ok) {
    return ok({ approval: approval.value, published: true });
  }
  if (!isStale(put.error)) {
    return err(describeFailure(put.error));
  }
  return attemptsLeft > 1 ? publish(input, pass, attemptsLeft - 1) : err(STALE_TWICE);
}

async function markRequests(
  input: PassInput,
  outcomes: readonly JoinOutcome[],
): Promise<readonly string[]> {
  const decided = outcomes.filter((outcome) => outcome.decision !== "waiting");
  const results = await Promise.all(
    decided.map(async (outcome) =>
      input.api.post(
        `/v1/caches/${input.cacheId}/join-requests/${encodeURIComponent(outcome.id)}/state`,
        { state: outcome.decision },
        nothing,
      ),
    ),
  );
  const problems: string[] = [];
  for (const [index, result] of results.entries()) {
    const outcome = decided[index];
    const alreadyDecided =
      !result.ok && result.error.kind === "server" && result.error.status === 409;
    if (!result.ok && !alreadyDecided && outcome !== undefined) {
      problems.push(
        `Could not mark ${outcome.label} as ${outcome.decision}: ${describeFailure(result.error)}`,
      );
    }
  }
  return problems;
}

/** Raises the vault's mark to the published roster and stores the next vault version. */
async function saveVault(
  input: PassInput,
  version: number,
  vaultVersion: number,
): Promise<Result<number, string>> {
  const sealed = await input.worker.advance(version);
  if (!sealed.ok) {
    return err(`The roster is published, but the vault could not be sealed again: ${sealed.error}`);
  }
  const next = vaultVersion + 1;
  const saved = await putVault(input.api, input.cacheId, { version: next, sealed: sealed.value });
  return saved.ok
    ? ok(next)
    : err(
        `The roster is published, but the vault could not be saved: ${describeFailure(saved.error)}`,
      );
}

/** One approval pass over the owner's chosen requests. Returns what happened. */
export async function approvePass(
  input: PassInput,
  pass: Pass,
  vaultVersion: number,
): Promise<Result<PassReport, string>> {
  const done = await publish(input, pass, ROSTER_ATTEMPTS_MAX);
  if (!done.ok) {
    return done;
  }
  const { outcomes, version } = done.value.approval;
  const problems = [...(await markRequests(input, outcomes))];
  let savedVersion = vaultVersion;
  if (done.value.published && version !== null) {
    const saved = await saveVault(input, version, vaultVersion);
    if (saved.ok) {
      savedVersion = saved.value;
    } else {
      problems.push(saved.error);
    }
  }
  return ok({
    added: outcomes.filter((o) => o.decision === "approved").map((o) => o.label),
    rejected: outcomes.filter((o) => o.decision === "rejected").length,
    rosterVersion: done.value.published ? version : null,
    problems,
    vaultVersion: savedVersion,
  });
}
