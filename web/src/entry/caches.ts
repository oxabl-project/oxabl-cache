import { signOut, startApp } from "../lib/app.ts";
import { el, requireButton, requireElement } from "../lib/dom.ts";
import { describeFailure } from "../lib/api.ts";
import { decodeMe } from "../lib/protocol.ts";
import { type AdminCache, decodeAdminCaches } from "../lib/tenant.ts";
import { cachesTable } from "../views/caches.ts";

async function main(): Promise<void> {
  const app = startApp();
  if (app === null) {
    return;
  }
  requireButton("sign-out").addEventListener("click", () => {
    void signOut(app);
  });
  const body = requireElement("caches-body");
  const me = await app.api.get("/v1/me", decodeMe);
  if (!me.ok) {
    body.replaceChildren(
      el(
        "p",
        { className: "notice error", attributes: { role: "alert" } },
        describeFailure(me.error),
      ),
    );
    return;
  }
  if (me.value.caches.length === 0) {
    body.replaceChildren(el("p", { className: "notice" }, "This account sees no cache yet."));
    return;
  }
  let admin: Map<string, AdminCache> | null = null;
  if (me.value.tenantAdmin) {
    const list = await app.api.get("/v1/tenant/caches", decodeAdminCaches);
    admin = list.ok ? new Map(list.value.map((cache) => [cache.id, cache])) : null;
  }
  body.replaceChildren(cachesTable(me.value.caches, admin));
}

await main();
