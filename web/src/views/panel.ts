import { type ApiFailure, describeFailure } from "../lib/api.ts";
import { el, requireElement } from "../lib/dom.ts";

/** One section of a page that loads on its own. */
export interface Panel {
  readonly content: (node: Node) => void;
  readonly failure: (failure: ApiFailure, forbiddenMessage: string) => void;
}

export const NEEDS_TENANT_ADMIN = "This needs a tenant admin. Your account is not one.";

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
  };
}
