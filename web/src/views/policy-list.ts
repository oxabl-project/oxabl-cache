import type { AccessPolicy } from "../lib/access.ts";
import { el, table } from "../lib/dom.ts";
import { formatInstant } from "../lib/format.ts";
import type { Grant } from "../lib/protocol.ts";

export const POLICY_EXPLANATION =
  "A policy says: people whose identity provider token holds this value in this claim may sign in and get these grants. A person who leaves the group loses the grants at their next sign-in.";

export const VALUE_NOTE = "The server never returns a policy's value, so it is not shown here.";

function grantsText(grants: readonly Grant[], cacheNames: ReadonlyMap<string, string>): string {
  return grants
    .map((grant) => {
      const name =
        grant.cache === null ? "every cache" : (cacheNames.get(grant.cache) ?? grant.cache);
      return `${grant.scopes.join(", ")} on ${name}`;
    })
    .join("; ");
}

export function policyList(
  policies: readonly AccessPolicy[],
  cacheNames: ReadonlyMap<string, string>,
  remove: (name: string, button: HTMLButtonElement) => void,
): HTMLElement {
  if (policies.length === 0) {
    return el(
      "p",
      { className: "notice" },
      "No access policy is set. Nobody can sign in through a policy.",
    );
  }
  return table(
    "Access policies",
    [
      { heading: "Name", cell: (policy: AccessPolicy) => policy.name },
      { heading: "Issuer", cell: (policy: AccessPolicy) => el("code", {}, policy.issuer) },
      { heading: "Claim", cell: (policy: AccessPolicy) => el("code", {}, policy.claim) },
      { heading: "Grants", cell: (policy: AccessPolicy) => grantsText(policy.grants, cacheNames) },
      {
        heading: "Created",
        cell: (policy: AccessPolicy) => formatInstant(policy.createdAtSeconds),
      },
      {
        heading: "Remove",
        cell: (policy: AccessPolicy) => {
          const button = el(
            "button",
            {
              className: "button",
              attributes: { type: "button", "aria-label": `Delete policy ${policy.name}` },
            },
            "Delete",
          );
          button.addEventListener("click", () => {
            remove(policy.name, button);
          });
          return button;
        },
      },
    ],
    policies,
  );
}
