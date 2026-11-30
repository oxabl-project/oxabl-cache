import { facts, el } from "../lib/dom.ts";
import { formatBytes } from "../lib/format.ts";
import type { CacheInfo, Me } from "../lib/protocol.ts";

export function connectionFacts(server: string, me: Me, info: CacheInfo): HTMLElement {
  return facts([
    ["Server URL", el("code", {}, server)],
    ["Tenant id", el("code", {}, me.tenant)],
    ["Cache id", el("code", {}, info.id)],
    ["Display name", info.displayName],
    ["Epoch", String(info.epoch)],
    ["Roster version", info.rosterVersion === 0 ? "none yet" : String(info.rosterVersion)],
    ["Dictionary version", String(info.dictionaryVersion)],
    ["Object store", info.storeKind],
    ["Signed in as", el("code", {}, me.principal)],
  ]);
}

export function quotaFacts(info: CacheInfo): HTMLElement {
  const { quota } = info;
  const meter = el(
    "meter",
    {
      attributes: {
        min: "0",
        max: String(Math.max(quota.hardBytes, 1)),
        value: String(Math.min(quota.liveBytes, Math.max(quota.hardBytes, 1))),
        "aria-label": "Live bytes against the hard quota",
      },
    },
    `${formatBytes(quota.liveBytes)} live`,
  );
  return el(
    "div",
    {},
    meter,
    facts([
      ["Hard quota", formatBytes(quota.hardBytes)],
      ["Live", formatBytes(quota.liveBytes)],
      ["Pending", formatBytes(quota.pendingBytes)],
      ["Stored (billed)", formatBytes(quota.storedBytes)],
      ["Reclaimable", formatBytes(quota.reclaimableBytes)],
    ]),
  );
}
