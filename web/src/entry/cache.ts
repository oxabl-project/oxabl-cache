import { paths, signOut, startApp } from "../lib/app.ts";
import { describeFailure } from "../lib/api.ts";
import { requireButton, requireElement } from "../lib/dom.ts";
import { isCacheId } from "../lib/ids.ts";
import { decodeCacheInfo, decodeMe } from "../lib/protocol.ts";
import { connectionFacts, quotaFacts } from "../views/facts.ts";
import { panel, revealPanels } from "../views/panel.ts";
import { loadAdminPanels, loadKeyPanels } from "./cache-panels.ts";
import { loadOwnerPanels } from "./owner-panels.ts";

function showProblem(message: string): void {
  requireElement("cache-title").textContent = "Cache";
  requireElement("cache-problem").hidden = false;
  requireElement("cache-problem-text").textContent = message;
  requireElement("cache-panels-loading").hidden = true;
}

async function main(): Promise<void> {
  const app = startApp();
  if (app === null) {
    return;
  }
  requireButton("sign-out").addEventListener("click", () => {
    void signOut(app);
  });
  const cacheId = new URLSearchParams(window.location.search).get("id");
  if (cacheId === null || !isCacheId(cacheId)) {
    showProblem("The address names no cache. Pick one from the list.");
    return;
  }
  const [me, info] = await Promise.all([
    app.api.get("/v1/me", decodeMe),
    app.api.get(`/v1/caches/${cacheId}`, decodeCacheInfo),
  ]);
  if (!me.ok || !info.ok) {
    const failure = me.ok ? (info.ok ? null : info.error) : me.error;
    showProblem(failure === null ? "" : describeFailure(failure));
    return;
  }
  requireElement("cache-title").textContent = info.value.displayName;
  panel("facts").content(connectionFacts(app.origin, me.value, info.value));
  panel("quota").content(quotaFacts(info.value));
  requireElement("back-link").setAttribute("href", paths.caches);
  try {
    await Promise.all([
      loadKeyPanels(app, me.value, info.value),
      loadAdminPanels(app, cacheId),
      loadOwnerPanels(app, cacheId),
    ]);
  } finally {
    revealPanels("cache-panels");
  }
}

await main();
