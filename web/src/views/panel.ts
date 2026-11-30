import { type ApiFailure, describeFailure } from "../lib/api.ts";
import { el, requireElement } from "../lib/dom.ts";

/** One section of a page that loads on its own. */
export interface Panel {
  readonly content: (node: Node) => void;
  readonly failure: (failure: ApiFailure, forbiddenMessage: string) => void;
  /** Says how the last action went, beside the panel's form. Needs `messages` on the panel. */
  readonly message: (kind: "ok" | "error", text: string) => void;
  /** Removes the last message. Needs `messages` on the panel. */
  readonly clearMessage: () => void;
}

/**
 * Shows the panels of a page together, in the place of its loading line. A panel that fills in
 * while the ones below it wait would push them down, so the panels stay out of the layout until
 * the last one has its answer. Needs `<group>-loading` and `<group>` in the page.
 */
export function revealPanels(group: string): void {
  requireElement(`${group}-loading`).hidden = true;
  requireElement(group).hidden = false;
}

export const NEEDS_TENANT_ADMIN = "This needs a tenant admin. Your account is not one.";
export const NEEDS_CACHE_ADMIN =
  "This needs a cache owner (cache:admin on this cache). Your account does not hold it.";

export function panel(id: string): Panel {
  const body = requireElement(`${id}-body`);
  return {
    content: (node) => {
      body.replaceChildren(node);
    },
    failure: (failure, forbiddenMessage) => {
      if (failure.kind === "forbidden") {
        body.replaceChildren(
          el(
            "p",
            { className: "notice", attributes: { "data-state": "needs-admin" } },
            forbiddenMessage,
          ),
        );
      } else {
        body.replaceChildren(
          el(
            "p",
            { className: "notice error", attributes: { role: "alert", "data-state": "error" } },
            describeFailure(failure),
          ),
        );
      }
    },
    message: (kind, text) => {
      const slot = requireElement(`${id}-message`);
      const attributes =
        kind === "error" ? { role: "alert", "data-state": "error" } : { role: "status" };
      slot.replaceChildren(
        el("p", { className: kind === "error" ? "notice error" : "notice", attributes }, text),
      );
    },
    clearMessage: () => {
      requireElement(`${id}-message`).replaceChildren();
    },
  };
}
