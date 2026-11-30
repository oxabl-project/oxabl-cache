// The page's end of the owner worker: it starts the worker, sends typed requests and returns
// typed answers. The page never holds the vault; it holds this handle.
import { OWNER_CALL_TIMEOUT_MS } from "./limits.ts";
import {
  type ChosenRole,
  decodeReplyMessage,
  fitsMessage,
  type JoinOutcome,
  readOutcomes,
  readRosterSummary,
  readVaultSummary,
  type RosterSummary,
  type VaultSummary,
  type WorkerReply,
  type WorkerRequest,
} from "./owner-messages.ts";
import { err, ok, type Result } from "./result.ts";

export interface ApproveInput {
  readonly roster: Uint8Array;
  readonly jwks: Uint8Array;
  readonly requests: string;
  readonly chosen: readonly ChosenRole[];
  readonly nowSeconds: number;
}

export interface Approval {
  readonly outcomes: readonly JoinOutcome[];
  readonly roster: Uint8Array | null;
  readonly version: number | null;
}

/** The worker's calls. Every failure is a sentence for the person, never a secret. */
export interface OwnerWorker {
  readonly open: (sealed: Uint8Array, passphrase: string) => Promise<Result<VaultSummary, string>>;
  readonly verifyRoster: (roster: Uint8Array) => Promise<Result<RosterSummary, string>>;
  readonly approve: (input: ApproveInput) => Promise<Result<Approval, string>>;
  /** Raises the high-water mark and returns the vault sealed again. */
  readonly advance: (version: number) => Promise<Result<Uint8Array, string>>;
  /** Frees the vault in the worker and ends the worker. */
  readonly lock: () => Promise<void>;
}

const POLICY_NAME = "oxabl-owner-worker";
const UNAVAILABLE = "The owner module is not running. Unlock the vault again.";
const TIMED_OUT = "The owner module did not answer in time. The vault is locked.";
const REFUSED = "The browser refused to start the owner module.";

interface ScriptUrlPolicy {
  createScriptURL: (input: string) => unknown;
}

interface PolicyFactory {
  createPolicy: (name: string, rules: { createScriptURL: (input: string) => string }) => unknown;
}

function isPolicyFactory(value: unknown): value is PolicyFactory {
  return typeof value === "object" && value !== null && "createPolicy" in value;
}

function isScriptUrlPolicy(value: unknown): value is ScriptUrlPolicy {
  return typeof value === "object" && value !== null && "createScriptURL" in value;
}

/**
 * Starts the worker. The page's policy requires Trusted Types for scripts, so the address goes
 * through a policy that accepts the built worker's address and nothing else.
 */
async function startWorker(origin: string): Promise<Result<Worker, string>> {
  try {
    const { default: workerUrl } = await import("../worker/owner-worker.ts?worker&url");
    const allowed = new URL(workerUrl, origin).href;
    const factory: unknown = Reflect.get(globalThis, "trustedTypes");
    let script: unknown = allowed;
    if (isPolicyFactory(factory)) {
      const policy = factory.createPolicy(POLICY_NAME, {
        createScriptURL: (input) => {
          if (input !== allowed) {
            throw new Error("only the owner worker's address may become a script");
          }
          return input;
        },
      });
      if (!isScriptUrlPolicy(policy)) {
        return err(REFUSED);
      }
      script = policy.createScriptURL(allowed);
    }
    const created: unknown = Reflect.construct(Worker, [script, { type: "module" }]);
    return created instanceof Worker ? ok(created) : err(REFUSED);
  } catch {
    return err(REFUSED);
  }
}

type Settle = (answer: Result<WorkerReply, string>) => void;

/** Sends one request at a time over the worker, with a timeout that ends the worker. */
interface Caller {
  readonly call: (request: WorkerRequest) => Promise<Result<WorkerReply, string>>;
  readonly close: () => void;
}

function createCaller(worker: Worker): Caller {
  const pending = new Map<number, Settle>();
  let nextId = 0;
  let running = true;
  const stop = (reason: string): void => {
    running = false;
    worker.terminate();
    for (const settle of pending.values()) {
      settle(err(reason));
    }
    pending.clear();
  };
  worker.addEventListener("message", (event: MessageEvent<unknown>) => {
    const message = decodeReplyMessage(event.data, "$");
    const settle = message.ok ? pending.get(message.value.id) : undefined;
    if (message.ok && settle !== undefined) {
      pending.delete(message.value.id);
      settle(ok(message.value.reply));
    }
  });
  worker.addEventListener("error", () => {
    stop(UNAVAILABLE);
  });
  const call: Caller["call"] = async (request) => {
    if (!running) {
      return err(UNAVAILABLE);
    }
    if (!fitsMessage(request)) {
      return err("The request is too large for the owner module.");
    }
    nextId += 1;
    const id = nextId;
    const answer = new Promise<Result<WorkerReply, string>>((resolve) => {
      pending.set(id, resolve);
    });
    const timer = setTimeout(() => {
      stop(TIMED_OUT);
    }, OWNER_CALL_TIMEOUT_MS);
    worker.postMessage({ id, request }, { transfer: [] });
    try {
      return await answer;
    } finally {
      clearTimeout(timer);
    }
  };
  return {
    call,
    close: () => {
      stop(UNAVAILABLE);
    },
  };
}

type Call = Caller["call"];

async function ask(call: Call, request: WorkerRequest): Promise<Result<WorkerReply, string>> {
  const answer = await call(request);
  if (answer.ok && answer.value.kind === "failed") {
    return err(answer.value.message);
  }
  return answer;
}

const UNEXPECTED = "The owner module answered something else than was asked.";

function toApi({ call, close }: Caller): OwnerWorker {
  return {
    open: async (sealed, passphrase) => {
      const answer = await ask(call, { kind: "open", sealed, passphrase });
      if (!answer.ok) {
        return answer;
      }
      return answer.value.kind === "vault"
        ? readVaultSummary(answer.value.summary)
        : err(UNEXPECTED);
    },
    verifyRoster: async (roster) => {
      const answer = await ask(call, { kind: "verifyRoster", roster });
      if (!answer.ok) {
        return answer;
      }
      return answer.value.kind === "roster"
        ? readRosterSummary(answer.value.description)
        : err(UNEXPECTED);
    },
    approve: async (input) => {
      const answer = await ask(call, {
        kind: "approve",
        roster: input.roster,
        jwks: input.jwks,
        requests: input.requests,
        chosen: input.chosen,
        nowSeconds: input.nowSeconds,
      });
      if (!answer.ok) {
        return answer;
      }
      if (answer.value.kind !== "approved") {
        return err(UNEXPECTED);
      }
      const { roster, version } = answer.value;
      const outcomes = readOutcomes(answer.value.outcomes);
      return outcomes.ok ? ok({ outcomes: outcomes.value, roster, version }) : outcomes;
    },
    advance: async (version) => {
      const answer = await ask(call, { kind: "advance", version });
      if (!answer.ok) {
        return answer;
      }
      return answer.value.kind === "advanced" ? ok(answer.value.vault) : err(UNEXPECTED);
    },
    lock: async () => {
      await call({ kind: "lock" });
      close();
    },
  };
}

/** Starts the owner worker, once for each unlock. */
export async function spawnOwnerWorker(origin: string): Promise<Result<OwnerWorker, string>> {
  const worker = await startWorker(origin);
  return worker.ok ? ok(toApi(createCaller(worker.value))) : worker;
}
