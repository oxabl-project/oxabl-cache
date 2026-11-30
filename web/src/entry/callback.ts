import { createApi } from "../lib/api.ts";
import { nowSeconds, paths } from "../lib/app.ts";
import { requireElement } from "../lib/dom.ts";
import { finishSignIn } from "../lib/signin.ts";

async function main(): Promise<void> {
  const query = new URLSearchParams(window.location.search);
  window.history.replaceState(null, "", paths.callback);
  const api = createApi({ origin: window.location.origin, token: null });
  const env = {
    origin: window.location.origin,
    callbackPath: paths.callback,
    storage: window.sessionStorage,
    nowSeconds,
  };
  const session = await finishSignIn(query, env, api);
  if (session.ok) {
    window.location.replace(paths.caches);
    return;
  }
  requireElement("callback-working").hidden = true;
  requireElement("callback-failure").hidden = false;
  requireElement("callback-detail").textContent = session.error.message;
}

await main();
