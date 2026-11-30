// The owner worker: the only code that calls the WebAssembly build. It holds at most one opened
// vault. The page sends the passphrase once, on `open`, and gets back only public facts.
import init, { OwnerVault } from "../wasm/oxabl_cache_web_crypto.js";
import { OWNER_FAILURE_CHARS_MAX, OWNER_MESSAGE_BYTES_MAX } from "../lib/limits.ts";
import {
  decodeRequestMessage,
  requestBytes,
  type RequestMessage,
  type WorkerReply,
  type WorkerRequest,
} from "../lib/owner-messages.ts";

const NO_VAULT = "no vault is unlocked";

function failed(error: unknown): WorkerReply {
  return { kind: "failed", message: String(error).slice(0, OWNER_FAILURE_CHARS_MAX) };
}

function approve(
  vault: OwnerVault,
  request: Extract<WorkerRequest, { kind: "approve" }>,
): WorkerReply {
  const result = vault.approve(
    request.roster,
    request.jwks,
    request.requests,
    "[]",
    JSON.stringify(request.chosen),
    request.nowSeconds,
  );
  try {
    const version = result.version;
    return {
      kind: "approved",
      outcomes: result.outcomes,
      roster: result.roster ?? null,
      version: version === undefined ? null : Number(version),
    };
  } finally {
    result.free();
  }
}

function useVault(vault: OwnerVault | null, request: WorkerRequest): WorkerReply {
  if (vault === null) {
    return { kind: "failed", message: NO_VAULT };
  }
  if (request.kind === "verifyRoster") {
    return { kind: "roster", description: vault.verifyRoster(request.roster) };
  }
  if (request.kind === "advance") {
    return { kind: "advanced", vault: vault.advance(BigInt(request.version)) };
  }
  return request.kind === "approve" ? approve(vault, request) : failed("not a vault request");
}

/** Holds the vault in a closure, so no module-level state exists. */
function createHandler(): (request: WorkerRequest) => WorkerReply {
  let vault: OwnerVault | null = null;
  const lock = (): void => {
    vault?.free();
    vault = null;
  };
  return (request) => {
    try {
      if (request.kind === "lock") {
        lock();
        return { kind: "locked" };
      }
      if (request.kind === "open") {
        lock();
        vault = OwnerVault.open(request.sealed, request.passphrase);
        return { kind: "vault", summary: vault.summary() };
      }
      return useVault(vault, request);
    } catch (error: unknown) {
      return failed(error);
    }
  };
}

// The listener is added before the module is ready, so no message sent early is lost.
const ready = init();
const handle = createHandler();

async function respond({ id, request }: RequestMessage): Promise<void> {
  let reply: WorkerReply;
  try {
    await ready;
    reply =
      requestBytes(request) > OWNER_MESSAGE_BYTES_MAX
        ? { kind: "failed", message: "the request is too large" }
        : handle(request);
  } catch (error: unknown) {
    reply = failed(error);
  }
  self.postMessage({ id, reply }, { transfer: [] });
}

self.addEventListener("message", (event: MessageEvent<unknown>) => {
  const message = decodeRequestMessage(event.data, "$");
  if (message.ok) {
    void respond(message.value);
  }
});
