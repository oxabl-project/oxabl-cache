import type { SignInIssuer } from "../lib/access.ts";
import { el, facts } from "../lib/dom.ts";
import type { Issuer } from "../lib/tenant.ts";

export interface IssuerActions {
  readonly use: (issuer: string, button: HTMLButtonElement) => void;
  readonly clear: (button: HTMLButtonElement) => void;
}

function current(signIn: SignInIssuer | null, actions: IssuerActions): HTMLElement {
  if (signIn === null) {
    return el(
      "p",
      { className: "notice", attributes: { "data-state": "no-sign-in" } },
      "No sign-in issuer is set. Nobody can sign in to the dashboard until you choose one below.",
    );
  }
  const clear = el(
    "button",
    { className: "button", attributes: { type: "button" } },
    "Clear the sign-in issuer",
  );
  clear.addEventListener("click", () => {
    actions.clear(clear);
  });
  return el(
    "div",
    {},
    facts([
      ["Sign-in issuer", el("code", {}, signIn.issuer)],
      ["Client id", el("code", {}, signIn.clientId)],
    ]),
    el("p", { className: "actions" }, clear),
  );
}

function chooser(issuers: readonly Issuer[], actions: IssuerActions): HTMLElement {
  if (issuers.length === 0) {
    return el(
      "p",
      { className: "notice" },
      "No OIDC issuer is registered for this tenant. Register one first (POST /v1/tenant/oidc/issuers), then choose it here.",
    );
  }
  const select = el(
    "select",
    { attributes: { id: "sign-in-issuer-select" } },
    ...issuers.map((issuer) =>
      el("option", { attributes: { value: issuer.issuer } }, issuer.issuer),
    ),
  );
  const use = el(
    "button",
    { className: "button primary", attributes: { type: "button" } },
    "Use as sign-in issuer",
  );
  use.addEventListener("click", () => {
    actions.use(select.value, use);
  });
  return el(
    "div",
    { className: "field-row" },
    el("label", { attributes: { for: "sign-in-issuer-select" } }, "Registered issuers"),
    select,
    use,
  );
}

/** The current sign-in issuer, with buttons to clear it or to choose another registered one. */
export function issuerChoiceView(
  signIn: SignInIssuer | null,
  issuers: readonly Issuer[],
  actions: IssuerActions,
): HTMLElement {
  return el("div", {}, current(signIn, actions), chooser(issuers, actions));
}
