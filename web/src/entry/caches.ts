import { describeFailure } from "../lib/api.ts";
import { decodeJoinRequests } from "../lib/access.ts";
import { type App, paths, signOut, startApp } from "../lib/app.ts";
import { el, requireButton, requireElement } from "../lib/dom.ts";
import { type CacheSummary, decodeMe } from "../lib/protocol.ts";
import { type AdminCache, decodeAdminCaches } from "../lib/tenant.ts";
import { cachesTable } from "../views/caches.ts";

/** Most caches whose pending join requests the list counts; the rest show no badge. */
const PENDING_COUNTS_MAX = 32;

/** Counts pending join requests for the caches the person owns. A failed count leaves no badge. */
async function countPending(
  app: App,
  caches: readonly CacheSummary[],
): Promise<Map<string, number>> {
  const owned = caches
    .filter((cache) => cache.scopes.includes("cache:admin"))
    .slice(0, PENDING_COUNTS_MAX);
  const counted = await Promise.all(
    owned.map(async (cache) => {
      const requests = await app.api.get(
        `/v1/caches/${cache.id}/join-requests`,
        decodeJoinRequests,
      );
      return requests.ok ? ([cache.id, requests.value.length] as const) : null;
    }),
  );
  const pending = new Map<string, number>();
  for (const entry of counted) {
    if (entry !== null) {
      pending.set(entry[0], entry[1]);
    }
  }
  return pending;
}

function showSignInLink(): void {
  requireElement("caches-links").replaceChildren(
    el("a", { attributes: { href: paths.signIn } }, "Sign-in settings"),
  );
}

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
  if (me.value.tenantAdmin) {
    showSignInLink();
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
  const { caches } = me.value;
  body.replaceChildren(cachesTable({ caches, admin, pending: new Map() }));
  const pending = await countPending(app, caches);
  if (pending.size > 0) {
    body.replaceChildren(cachesTable({ caches, admin, pending }));
  }
}

await main();
