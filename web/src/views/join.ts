import { el, table } from "../lib/dom.ts";
import type { JoinRequest } from "../lib/access.ts";
import { formatInstant, formatRelative } from "../lib/format.ts";
import { copyButton } from "./copy.ts";

export const APPROVE_COMMAND = "oxabl-cache approve --admit groups=<group>";

const DESCRIPTOR_HEAD_CHARS = 32;
const DESCRIPTOR_TAIL_CHARS = 8;

/** A descriptor with its middle cut out; the full text is the cell's title. */
export function shortDescriptor(descriptor: string): string {
  if (descriptor.length <= DESCRIPTOR_HEAD_CHARS + DESCRIPTOR_TAIL_CHARS + 1) {
    return descriptor;
  }
  return `${descriptor.slice(0, DESCRIPTOR_HEAD_CHARS)}…${descriptor.slice(-DESCRIPTOR_TAIL_CHARS)}`;
}

function approveHelp(): HTMLElement {
  return el(
    "div",
    {},
    el(
      "p",
      {},
      "The dashboard does not approve requests. The owner's client checks each sign-in itself: it reads the issuer's keys, verifies the ID token and recomputes the request's nonce, and trusts nothing this server says. An owner runs, in a checkout of the repository:",
    ),
    el(
      "pre",
      { attributes: { tabindex: "0", "data-testid": "approve-command" } },
      el("code", {}, APPROVE_COMMAND),
    ),
    copyButton("Copy command", APPROVE_COMMAND),
    el(
      "p",
      {},
      "Replace ",
      el("code", {}, "<group>"),
      " with the group a request's sign-in must hold to be admitted.",
    ),
  );
}

export function joinRequestsView(
  requests: readonly JoinRequest[],
  nowSeconds: number,
): HTMLElement {
  const list =
    requests.length === 0
      ? el("p", { className: "notice" }, "No join request is waiting.")
      : table(
          "Pending join requests",
          [
            { heading: "Who", cell: (request: JoinRequest) => request.label },
            {
              heading: "Asked",
              cell: (request: JoinRequest) =>
                `${formatRelative(request.createdAtSeconds, nowSeconds)} (${formatInstant(request.createdAtSeconds)})`,
            },
            {
              heading: "Device descriptor",
              cell: (request: JoinRequest) =>
                el(
                  "code",
                  { attributes: { title: request.descriptor } },
                  shortDescriptor(request.descriptor),
                ),
            },
          ],
          requests,
        );
  return el("div", {}, list, approveHelp());
}
