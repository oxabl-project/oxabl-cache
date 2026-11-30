import type { PolicyInput } from "../lib/access.ts";
import { el } from "../lib/dom.ts";
import type { CacheSummary } from "../lib/protocol.ts";
import type { Issuer } from "../lib/tenant.ts";

const DEFAULT_CLAIM = "groups";

interface GrantRow {
  readonly cache: string;
  readonly read: HTMLInputElement;
  readonly writePersonal: HTMLInputElement;
}

function field(id: string, label: string, input: HTMLElement, hint?: string): HTMLElement {
  const children = [el("label", { attributes: { for: id } }, label), input];
  if (hint !== undefined) {
    children.push(el("span", { className: "hint" }, hint));
  }
  return el("div", { className: "field" }, ...children);
}

function checkbox(id: string): HTMLInputElement {
  return el("input", { attributes: { type: "checkbox", id } });
}

function grantRow(cache: CacheSummary, index: number): { row: GrantRow; node: HTMLElement } {
  const read = checkbox(`grant-read-${String(index)}`);
  const writePersonal = checkbox(`grant-write-${String(index)}`);
  writePersonal.disabled = true;
  read.addEventListener("change", () => {
    writePersonal.disabled = !read.checked;
    if (!read.checked) {
      writePersonal.checked = false;
    }
  });
  const node = el(
    "tr",
    {},
    el("th", { attributes: { scope: "row" } }, cache.displayName),
    el("td", {}, el("label", {}, read, ` read on ${cache.displayName}`)),
    el("td", {}, el("label", {}, writePersonal, ` also write:personal on ${cache.displayName}`)),
  );
  return { row: { cache: cache.id, read, writePersonal }, node };
}

function grantsTable(caches: readonly CacheSummary[]): { rows: GrantRow[]; node: HTMLElement } {
  const built = caches.map((cache, index) => grantRow(cache, index));
  const node = el(
    "div",
    { className: "scroll" },
    el(
      "table",
      {},
      el("caption", { className: "visually-hidden" }, "Grants for each cache"),
      el("tbody", {}, ...built.map((entry) => entry.node)),
    ),
  );
  return { rows: built.map((entry) => entry.row), node };
}

export interface PolicyFormActions {
  readonly create: (input: PolicyInput, button: HTMLButtonElement) => void;
}

/** The create-policy form. It is not a `<form>`: the page's policy forbids submitting forms. */
export function policyForm(
  issuers: readonly Issuer[],
  caches: readonly CacheSummary[],
  actions: PolicyFormActions,
): HTMLElement {
  if (issuers.length === 0 || caches.length === 0) {
    return el(
      "p",
      { className: "notice" },
      "To add a policy, the tenant needs a registered issuer and at least one cache.",
    );
  }
  const name = el("input", {
    attributes: { id: "policy-name", type: "text", autocomplete: "off" },
  });
  const issuer = el(
    "select",
    { attributes: { id: "policy-issuer" } },
    ...issuers.map((item) => el("option", { attributes: { value: item.issuer } }, item.issuer)),
  );
  const claim = el("input", {
    attributes: { id: "policy-claim", type: "text", autocomplete: "off", value: DEFAULT_CLAIM },
  });
  const value = el("input", {
    attributes: { id: "policy-value", type: "text", autocomplete: "off", spellcheck: "false" },
  });
  const grants = grantsTable(caches);
  const create = el(
    "button",
    { className: "button primary", attributes: { type: "button" } },
    "Add policy",
  );
  create.addEventListener("click", () => {
    actions.create(
      {
        name: name.value,
        issuer: issuer.value,
        claim: claim.value,
        value: value.value,
        grants: grants.rows
          .filter((row) => row.read.checked)
          .map((row) => ({ cache: row.cache, writePersonal: row.writePersonal.checked })),
      },
      create,
    );
  });
  return el(
    "div",
    {
      className: "policy-form",
      attributes: { role: "group", "aria-label": "Add an access policy" },
    },
    el("h3", {}, "Add a policy"),
    field("policy-name", "Name", name, "1 to 128 characters."),
    field("policy-issuer", "Issuer", issuer),
    field("policy-claim", "Claim", claim, "Usually groups."),
    field("policy-value", "Value", value, "The group the claim must hold, 1 to 512 bytes."),
    el("p", {}, "Grants"),
    grants.node,
    el("p", { className: "actions" }, create),
  );
}
