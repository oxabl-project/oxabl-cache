import type { VaultSummary } from "../lib/owner-messages.ts";
import type { OwnerWorker } from "../lib/owner-worker.ts";

/** An unlocked vault: the handle to its worker, its public facts and its stored version. */
export interface OwnerSession {
  readonly worker: OwnerWorker;
  readonly summary: VaultSummary;
  /** The version of the vault the server holds. A saved pass raises it. */
  vaultVersion: number;
}

/** Whether the owner key is unlocked in this tab; the panels redraw when it changes. */
export interface OwnerState {
  readonly current: () => OwnerSession | null;
  readonly set: (session: OwnerSession | null) => void;
  readonly onChange: (listener: () => void) => void;
}

export function createOwnerState(): OwnerState {
  let session: OwnerSession | null = null;
  const listeners: (() => void)[] = [];
  return {
    current: () => session,
    set: (next) => {
      session = next;
      for (const listener of listeners) {
        listener();
      }
    },
    onChange: (listener) => {
      listeners.push(listener);
    },
  };
}
