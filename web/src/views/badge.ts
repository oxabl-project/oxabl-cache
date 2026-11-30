import { el, requireElement } from "../lib/dom.ts";

/** The text of a pending-requests badge. */
export function badgeText(count: number): string {
  return `${String(count)} pending`;
}

/** A badge for a table cell, or `null` when nothing is pending. */
export function pendingBadge(count: number | undefined): HTMLElement | null {
  if (count === undefined || count === 0) {
    return null;
  }
  return el(
    "span",
    {
      className: "badge",
      attributes: {
        "data-testid": "pending-badge",
        "aria-label": `${badgeText(count)} join requests`,
      },
    },
    badgeText(count),
  );
}

/** Fills the badge that a panel title holds, or leaves it hidden when nothing is pending. */
export function showTitleBadge(panelId: string, count: number): void {
  const badge = requireElement(`${panelId}-badge`);
  badge.hidden = count === 0;
  badge.textContent = count === 0 ? "" : badgeText(count);
}
