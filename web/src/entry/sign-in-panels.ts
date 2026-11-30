import { type ApiFailure, describeFailure, nothing } from "../lib/api.ts";
import type { App } from "../lib/app.ts";
import {
  decodeAccessPolicies,
  decodeCreatedPolicy,
  decodeSignInIssuer,
  type PolicyInput,
  validatePolicy,
} from "../lib/access.ts";
import { el } from "../lib/dom.ts";
import { decodeMe } from "../lib/protocol.ts";
import { decodeIssuers } from "../lib/tenant.ts";
import { issuerChoiceView } from "../views/issuer-choice.ts";
import { NEEDS_TENANT_ADMIN, panel } from "../views/panel.ts";
import { policyForm } from "../views/policy-form.ts";
import { POLICY_EXPLANATION, policyList, VALUE_NOTE } from "../views/policy-list.ts";

const SIGN_IN_PATH = "/v1/tenant/sign-in";
const POLICIES_PATH = "/v1/tenant/access-policies";

/** The words for a failed action. The server's own message is shown for 400, 409 and 501. */
function describeAction(failure: ApiFailure): string {
  return failure.kind === "forbidden" ? NEEDS_TENANT_ADMIN : describeFailure(failure);
}

/** Runs one action with its button disabled, so a double click sends one request. */
async function withButton(button: HTMLButtonElement, action: () => Promise<void>): Promise<void> {
  button.disabled = true;
  try {
    await action();
  } finally {
    button.disabled = false;
  }
}

export async function loadIssuerPanel(app: App, reload: () => Promise<void>): Promise<void> {
  const [signIn, issuers] = await Promise.all([
    app.api.get(SIGN_IN_PATH, decodeSignInIssuer),
    app.api.get("/v1/tenant/oidc/issuers", decodeIssuers),
  ]);
  const view = panel("sign-in-issuer");
  if (!issuers.ok) {
    view.failure(issuers.error, NEEDS_TENANT_ADMIN);
    return;
  }
  if (!signIn.ok && signIn.error.kind !== "not_found") {
    view.failure(signIn.error, NEEDS_TENANT_ADMIN);
    return;
  }
  view.content(
    issuerChoiceView(signIn.ok ? signIn.value : null, issuers.value, {
      use: (issuer, button) => {
        void withButton(button, async () => {
          const done = await app.api.put(SIGN_IN_PATH, { issuer }, nothing);
          view.message(
            done.ok ? "ok" : "error",
            done.ok ? "The sign-in issuer is set." : describeAction(done.error),
          );
          if (done.ok) {
            await reload();
          }
        });
      },
      clear: (button) => {
        void withButton(button, async () => {
          const done = await app.api.remove(SIGN_IN_PATH, undefined, nothing);
          view.message(
            done.ok ? "ok" : "error",
            done.ok ? "The sign-in issuer is cleared." : describeAction(done.error),
          );
          if (done.ok) {
            await reload();
          }
        });
      },
    }),
  );
}

export async function loadPolicyPanel(app: App, reload: () => Promise<void>): Promise<void> {
  const [policies, issuers, me] = await Promise.all([
    app.api.get(POLICIES_PATH, decodeAccessPolicies),
    app.api.get("/v1/tenant/oidc/issuers", decodeIssuers),
    app.api.get("/v1/me", decodeMe),
  ]);
  const view = panel("access-policies");
  if (!policies.ok) {
    view.failure(policies.error, NEEDS_TENANT_ADMIN);
    return;
  }
  const caches = me.ok ? me.value.caches : [];
  const names = new Map(caches.map((cache) => [cache.id, cache.displayName]));
  const create = async (input: PolicyInput, button: HTMLButtonElement): Promise<void> => {
    const valid = validatePolicy(input);
    if (!valid.ok) {
      view.message("error", valid.error.join(" "));
      return;
    }
    await withButton(button, async () => {
      const done = await app.api.post(POLICIES_PATH, valid.value, decodeCreatedPolicy);
      view.message(
        done.ok ? "ok" : "error",
        done.ok ? `The policy ${done.value} is saved.` : describeAction(done.error),
      );
      if (done.ok) {
        await reload();
      }
    });
  };
  const remove = (name: string, button: HTMLButtonElement): void => {
    void withButton(button, async () => {
      const done = await app.api.remove(POLICIES_PATH, { name }, nothing);
      view.message(
        done.ok ? "ok" : "error",
        done.ok ? `The policy ${name} is deleted.` : describeAction(done.error),
      );
      if (done.ok) {
        await reload();
      }
    });
  };
  view.content(
    el(
      "div",
      {},
      el("p", {}, POLICY_EXPLANATION),
      el("p", { className: "hint" }, VALUE_NOTE),
      policyList(policies.value, names, remove),
      policyForm(issuers.ok ? issuers.value : [], caches, {
        create: (input, button) => {
          void create(input, button);
        },
      }),
    ),
  );
}
