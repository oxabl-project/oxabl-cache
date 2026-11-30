import { el, facts } from "../lib/dom.ts";
import type { VaultSummary } from "../lib/owner-messages.ts";
import { copyButton } from "./copy.ts";

export const VAULT_COMMAND = "oxabl-cache owner vault";

export const TRUST_NOTE =
  "The owner key stays in this tab, inside the owner module, until you lock it or close the tab. It is never sent anywhere. Whoever controls the server could serve a page that steals it, so unlock it only on a dashboard you trust (see docs/security.md, “The owner key in the browser”).";

/** No vault yet: the owner makes one with the CLI, once. */
export function noVaultView(): HTMLElement {
  return el(
    "div",
    {},
    el(
      "p",
      { attributes: { "data-state": "no-vault" } },
      "This account has no owner vault for this cache. An owner makes one once, in a checkout of the repository:",
    ),
    el(
      "pre",
      { attributes: { tabindex: "0", "data-testid": "vault-command" } },
      el("code", {}, VAULT_COMMAND),
    ),
    copyButton("Copy command", VAULT_COMMAND),
    el(
      "p",
      {},
      "The command prints a passphrase once. Keep it in your password manager: it is the only way to open the vault, and nobody can recover it.",
    ),
  );
}

export interface LockedActions {
  /** Called with the passphrase; the field is already cleared. */
  readonly unlock: (passphrase: string, button: HTMLButtonElement) => void;
}

/** A sealed vault is stored: ask for its passphrase. */
export function lockedView(actions: LockedActions): HTMLElement {
  const input = el("input", {
    attributes: {
      id: "owner-passphrase",
      type: "password",
      autocomplete: "current-password",
      spellcheck: "false",
    },
  });
  const button = el(
    "button",
    { className: "button primary", attributes: { type: "button" } },
    "Unlock",
  );
  const submit = (): void => {
    const passphrase = input.value;
    input.value = "";
    if (passphrase !== "") {
      actions.unlock(passphrase, button);
    }
  };
  button.addEventListener("click", submit);
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      submit();
    }
  });
  return el(
    "div",
    { attributes: { "data-state": "locked" } },
    el(
      "p",
      {},
      "The owner key is locked. Enter the vault's passphrase to approve join requests here.",
    ),
    el(
      "div",
      { className: "field" },
      el("label", { attributes: { for: "owner-passphrase" } }, "Vault passphrase"),
      input,
    ),
    el("p", { className: "actions" }, button),
  );
}

export interface UnlockedActions {
  readonly lock: (button: HTMLButtonElement) => void;
}

export function unlockedView(summary: VaultSummary, actions: UnlockedActions): HTMLElement {
  const lock = el("button", { className: "button", attributes: { type: "button" } }, "Lock");
  lock.addEventListener("click", () => {
    actions.lock(lock);
  });
  return el(
    "div",
    { className: "screen screen-material", attributes: { "data-state": "unlocked" } },
    facts([
      ["Status", "Unlocked"],
      [
        "Owner signing key",
        el("code", { attributes: { "data-testid": "owner-signing-key" } }, summary.signingKey),
      ],
      ["Cache", "This vault belongs to this cache."],
    ]),
    el("p", { className: "hint" }, TRUST_NOTE),
    el("p", { className: "actions" }, lock),
  );
}
