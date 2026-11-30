import type { JoinRequest } from "../lib/access.ts";
import type { ReviewedRequest } from "../lib/approval.ts";
import { el, table } from "../lib/dom.ts";
import { formatInstant, formatRelative } from "../lib/format.ts";
import type { ChosenRole, JoiningRole } from "../lib/owner-messages.ts";
import { shortDescriptor } from "./join.ts";

export interface ApproveActions {
  readonly add: (chosen: readonly ChosenRole[], button: HTMLButtonElement) => void;
}

const LEAVE = "leave";

/** "verified" is a passing check, so it takes the pass colour; "rejected" takes the error colour. */
function verdict(reviewed: ReviewedRequest): Node | string {
  const { outcome } = reviewed;
  if (outcome === null) {
    return "not checked";
  }
  if (outcome.decision === "rejected") {
    return el(
      "span",
      { className: "verdict-error" },
      `rejected: ${outcome.reason ?? "the sign-in did not verify"}`,
    );
  }
  return el("span", { className: "verdict-ok" }, "verified");
}

function roleSelect(request: JoinRequest): HTMLSelectElement {
  const select = el(
    "select",
    { attributes: { id: `role-${request.id}`, "aria-label": `Role for ${request.label}` } },
    el("option", { attributes: { value: "reader" } }, "reader"),
    el("option", { attributes: { value: "developer" } }, "developer"),
    el("option", { attributes: { value: LEAVE } }, "leave waiting"),
  );
  select.value = "reader";
  return select;
}

function joiningRole(value: string): JoiningRole | null {
  return value === "reader" || value === "developer" ? value : null;
}

/** The pending requests with the owner's own check, a role for each verified one, and the button. */
export function approvalView(
  requests: readonly ReviewedRequest[],
  nowSeconds: number,
  actions: ApproveActions,
): HTMLElement {
  const selects = new Map<string, HTMLSelectElement>();
  const verified = requests.filter((entry) => entry.outcome?.decision === "waiting");
  const role = (entry: ReviewedRequest): Node | string => {
    if (entry.outcome?.decision !== "waiting") {
      return "";
    }
    const select = roleSelect(entry.request);
    selects.set(entry.request.id, select);
    return select;
  };
  const list =
    requests.length === 0
      ? el("p", { className: "notice" }, "No join request is waiting.")
      : table(
          "Pending join requests",
          [
            { heading: "Who", cell: (entry: ReviewedRequest) => entry.request.label },
            {
              heading: "Asked",
              cell: (entry: ReviewedRequest) =>
                `${formatRelative(entry.request.createdAtSeconds, nowSeconds)} (${formatInstant(entry.request.createdAtSeconds)})`,
            },
            {
              heading: "Device descriptor",
              cell: (entry: ReviewedRequest) =>
                el(
                  "code",
                  { attributes: { title: entry.request.descriptor } },
                  shortDescriptor(entry.request.descriptor),
                ),
            },
            { heading: "Sign-in check", cell: verdict },
            { heading: "Role", cell: role },
          ],
          requests,
        );
  const add = el(
    "button",
    { className: "button primary", attributes: { type: "button" } },
    "Add to the roster",
  );
  add.disabled = verified.length === 0;
  add.addEventListener("click", () => {
    const chosen: ChosenRole[] = [];
    for (const [id, select] of selects) {
      const picked = joiningRole(select.value);
      if (picked !== null) {
        chosen.push({ id, role: picked });
      }
    }
    actions.add(chosen, add);
  });
  return el(
    "div",
    {},
    el(
      "p",
      {},
      "This browser checked each sign-in itself, against the issuer your vault pins: the issuer's keys, the signature, the audience, the age, and the device the sign-in is bound to. It trusted nothing the server said.",
    ),
    list,
    el("p", { className: "actions" }, add),
  );
}
