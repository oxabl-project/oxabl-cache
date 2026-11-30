import { decodeJoinRequests } from "../lib/access.ts";
import type { App } from "../lib/app.ts";
import { showTitleBadge } from "../views/badge.ts";
import { joinRequestsView } from "../views/join.ts";
import { NEEDS_CACHE_ADMIN, panel } from "../views/panel.ts";

/** Lists the pending join requests of a cache, and puts their count in the panel title. */
export async function loadJoinPanel(app: App, cacheId: string): Promise<void> {
  const requests = await app.api.get(`/v1/caches/${cacheId}/join-requests`, decodeJoinRequests);
  const view = panel("join-requests");
  if (requests.ok) {
    showTitleBadge("join-requests", requests.value.length);
    view.content(joinRequestsView(requests.value, app.nowSeconds()));
  } else {
    view.failure(requests.error, NEEDS_CACHE_ADMIN);
  }
}
