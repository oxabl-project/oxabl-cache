import type { App } from "../lib/app.ts";
import { spawnOwnerWorker } from "../lib/owner-worker.ts";
import { getVault, type StoredVault } from "../lib/vault-api.ts";
import { lockedView, noVaultView, unlockedView } from "../views/owner-key.ts";
import { NEEDS_CACHE_ADMIN, panel } from "../views/panel.ts";
import type { OwnerState } from "./owner-state.ts";

export interface OwnerPanelEnv {
  readonly app: App;
  readonly cacheId: string;
  readonly owner: OwnerState;
}

const NOT_OPENED = "The vault did not open. Check the passphrase.";
const OTHER_CACHE = "This vault belongs to another cache, so it is not used here.";

type Redraw = () => Promise<void>;

/** Frees the vault in its worker, ends the worker and shows the locked panel again. */
async function lock(env: OwnerPanelEnv, button: HTMLButtonElement, relock: Redraw): Promise<void> {
  button.disabled = true;
  await env.owner.current()?.worker.lock();
  env.owner.set(null);
  await relock();
}

/** Tries the passphrase in a new worker. A failure ends the worker and keeps nothing. */
async function unlock(
  env: OwnerPanelEnv,
  stored: StoredVault,
  passphrase: string,
  button: HTMLButtonElement,
  relock: Redraw,
): Promise<void> {
  const view = panel("owner-vault");
  button.disabled = true;
  const started = await spawnOwnerWorker(env.app.origin);
  if (!started.ok) {
    view.message("error", started.error);
    button.disabled = false;
    return;
  }
  const worker = started.value;
  const opened = await worker.open(stored.sealed, passphrase);
  if (!opened.ok || opened.value.cache !== env.cacheId) {
    await worker.lock();
    view.message("error", opened.ok ? OTHER_CACHE : `${NOT_OPENED} (${opened.error})`);
    button.disabled = false;
    return;
  }
  const summary = opened.value;
  view.clearMessage();
  env.owner.set({ worker, summary, vaultVersion: stored.version });
  view.content(
    unlockedView(summary, {
      lock: (lockButton) => {
        void lock(env, lockButton, relock);
      },
    }),
  );
}

/** The "Owner key" panel: explain, unlock or lock the vault the server keeps for this owner. */
export async function loadOwnerPanel(env: OwnerPanelEnv): Promise<void> {
  const view = panel("owner-vault");
  view.clearMessage();
  const stored = await getVault(env.app.api, env.cacheId);
  if (!stored.ok) {
    if (stored.error.kind === "not_found") {
      view.content(noVaultView());
    } else {
      view.failure(stored.error, NEEDS_CACHE_ADMIN);
    }
    return;
  }
  view.content(
    lockedView({
      unlock: (passphrase, button) => {
        void unlock(env, stored.value, passphrase, button, async () => loadOwnerPanel(env));
      },
    }),
  );
}
