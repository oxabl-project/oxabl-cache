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

/** The tenant's own view of its caches, for a tenant admin; `null` when it is not wanted or failed. */
async function adminCaches(
  app: App,
  tenantAdmin: boolean,
): Promise<Map<string, AdminCache> | null> {
  if (!tenantAdmin) {
    return null;
  }
  const list = await app.api.get("/v1/tenant/caches", decodeAdminCaches);
  return list.ok ? new Map(list.value.map((cache) => [cache.id, cache])) : null;
}

/** The link to the sign-in settings, which only a tenant admin can use. It goes inside the list's
 * container: a line above the container would push it down. */
function signInLink(): HTMLElement {
  return el("p", {}, el("a", { attributes: { href: paths.signIn } }, "Sign-in settings"));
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
  const { caches, tenantAdmin } = me.value;
  // The list, its admin columns and its pending badges arrive together. A badge that came later
  // would widen the name column and move every column beside it.
  const [admin, pending] = await Promise.all([
    adminCaches(app, tenantAdmin),
    countPending(app, caches),
  ]);
  const list =
    caches.length === 0
      ? el("p", { className: "notice" }, "This account sees no cache yet.")
      : cachesTable({ caches, admin, pending });
  body.replaceChildren(...(tenantAdmin ? [signInLink(), list] : [list]));
}

await main();
