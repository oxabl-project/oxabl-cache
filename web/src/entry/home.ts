import type { ApiFailure } from "../lib/api.ts";
import { nowSeconds, paths } from "../lib/app.ts";
import { requireButton, requireElement } from "../lib/dom.ts";
import { isTenantId } from "../lib/ids.ts";
import type { LoginConfig } from "../lib/protocol.ts";
import { loadSession } from "../lib/session.ts";
import { beginSignIn, fetchLoginConfig } from "../lib/signin.ts";

const STATES = ["loading", "ready", "not-set-up", "failed"] as const;
type State = (typeof STATES)[number];

const REASONS: Readonly<Record<string, string>> = {
  expired: "Your session ended. Sign in again.",
  signedout: "You are signed out.",
};

const TENANT_NEEDED =
  "This server hosts several tenants. Open the dashboard from the link your tenant admin gave you: it carries the tenant in the address.";

/** Shows one state and the reason for the visit in the same frame, so the line that says why
 * does not push the state down. */
function show(state: State, detail: string | undefined, reason: string): void {
  requireElement("reason").textContent = reason;
  for (const name of STATES) {
    requireElement(`state-${name}`).hidden = name !== state;
  }
  if (detail !== undefined) {
    requireElement("failure-detail").textContent = detail;
  }
}

function describeConfigFailure(failure: ApiFailure, tenantRequested: string | null): string {
  if (failure.kind === "server" && failure.status === 400 && tenantRequested === null) {
    return TENANT_NEEDED;
  }
  return "The cache server could not say how to sign in.";
}

interface SignInTarget {
  readonly config: LoginConfig;
  readonly tenantRequested: string | null;
  readonly storage: Storage;
}

async function start(target: SignInTarget, button: HTMLButtonElement): Promise<void> {
  const env = {
    origin: window.location.origin,
    callbackPath: paths.callback,
    storage: target.storage,
    nowSeconds,
  };
  const started = await beginSignIn(target.config, target.tenantRequested, env);
  if (started.ok) {
    window.location.assign(started.value);
  } else {
    button.disabled = false;
    show("failed", started.error.message, requireElement("reason").textContent);
  }
}

function wireSignIn(target: SignInTarget): void {
  const button = requireButton("sign-in");
  button.addEventListener("click", () => {
    button.disabled = true;
    void start(target, button);
  });
}

async function main(): Promise<void> {
  const storage = window.sessionStorage;
  if (loadSession(storage, nowSeconds()) !== null) {
    window.location.replace(paths.caches);
    return;
  }
  const query = new URLSearchParams(window.location.search);
  const reason = REASONS[query.get("reason") ?? ""] ?? "";
  const tenantRequested = query.get("tenant");
  if (tenantRequested !== null && !isTenantId(tenantRequested)) {
    show("failed", "The tenant in the address is not a tenant id.", reason);
    return;
  }
  const config = await fetchLoginConfig(window.location.origin, tenantRequested);
  if (config.ok) {
    wireSignIn({ config: config.value, tenantRequested, storage });
    show("ready", undefined, reason);
  } else if (config.error.kind === "not_found") {
    show("not-set-up", undefined, reason);
  } else {
    show("failed", describeConfigFailure(config.error, tenantRequested), reason);
  }
}

await main();
