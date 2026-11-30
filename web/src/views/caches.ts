import { el, table } from "../lib/dom.ts";
import { formatBytes, formatInstant } from "../lib/format.ts";
import { paths } from "../lib/app.ts";
import { pendingBadge } from "./badge.ts";
import type { CacheSummary } from "../lib/protocol.ts";
import type { AdminCache } from "../lib/tenant.ts";

function usage(cache: CacheSummary): HTMLElement {
  const { liveBytes, hardBytes } = cache.quota;
  const label = `${formatBytes(liveBytes)} of ${formatBytes(hardBytes)}`;
  if (hardBytes === 0) {
    return el("span", {}, label);
  }
  const meter = el(
    "meter",
    {
      attributes: {
        min: "0",
        max: String(hardBytes),
        value: String(Math.min(liveBytes, hardBytes)),
        "aria-label": `Live bytes of ${cache.displayName}`,
      },
    },
    label,
  );
  return el("span", { className: "usage" }, meter, " ", label);
}

export interface CachesTableData {
  readonly caches: readonly CacheSummary[];
  readonly admin: ReadonlyMap<string, AdminCache> | null;
  /** Pending join requests for each cache whose count is known. */
  readonly pending: ReadonlyMap<string, number>;
}

export function cachesTable(data: CachesTableData): HTMLElement {
  const { caches, admin, pending } = data;
  const columns = [
    {
      heading: "Name",
      cell: (cache: CacheSummary) => {
        const link = el("a", { attributes: { href: paths.cache(cache.id) } }, cache.displayName);
        const badge = pendingBadge(pending.get(cache.id));
        return badge === null ? link : el("span", {}, link, " ", badge);
      },
    },
    { heading: "Cache id", cell: (cache: CacheSummary) => el("code", {}, cache.id) },
    {
      heading: "Your access",
      cell: (cache: CacheSummary) => (cache.scopes.length === 0 ? "none" : cache.scopes.join(", ")),
    },
    { heading: "Epoch", cell: (cache: CacheSummary) => String(cache.epoch) },
    {
      heading: "Roster",
      cell: (cache: CacheSummary) =>
        cache.rosterVersion === 0 ? "none yet" : `v${String(cache.rosterVersion)}`,
    },
    { heading: "Usage", cell: usage },
  ];
  if (admin === null) {
    return table("Caches", columns, caches);
  }
  const extra = [
    {
      heading: "Retention",
      cell: (cache: CacheSummary) => {
        const row = admin.get(cache.id);
        return row === undefined ? "" : `${String(row.retentionDays)} days`;
      },
    },
    {
      heading: "Created",
      cell: (cache: CacheSummary) => {
        const row = admin.get(cache.id);
        return row === undefined ? "" : formatInstant(row.createdAtSeconds);
      },
    },
  ];
  return table("Caches", [...columns, ...extra], caches);
}
