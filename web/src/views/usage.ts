import { assert } from "../lib/assert.ts";
import { el } from "../lib/dom.ts";
import type { Quota } from "../lib/protocol.ts";

/** How close a cache is to its hard quota: `ok` below 80%, `warn` from 80%, `full` at the quota. */
export type UsageLevel = "ok" | "warn" | "full";

/** A cache is `warn` from this share of its hard quota, as the fraction `4/5`. */
const WARN_NUMERATOR = 4;
const WARN_DENOMINATOR = 5;

/**
 * Whole numbers only, so a cache at exactly 80% or 100% lands on the same side everywhere. Pending
 * bytes count towards `full` and not towards `warn`: the bar draws the live bytes, and the colour
 * that disagrees with the bar's length would read as a mistake.
 */
export function usageLevel(quota: Quota): UsageLevel {
  assert(quota.hardBytes > 0, "a usage level needs a hard quota");
  if (quota.liveBytes + quota.pendingBytes >= quota.hardBytes) {
    return "full";
  }
  return quota.liveBytes * WARN_DENOMINATOR >= quota.hardBytes * WARN_NUMERATOR ? "warn" : "ok";
}

/**
 * The live bytes against the hard quota, as a filled bar. `data-level` carries the severity for the
 * stylesheet, which colours the fill. A quota of zero has no bar to draw.
 */
export function usageMeter(quota: Quota, ariaLabel: string, text: string): HTMLElement {
  return el(
    "meter",
    {
      attributes: {
        min: "0",
        max: String(quota.hardBytes),
        value: String(Math.min(quota.liveBytes, quota.hardBytes)),
        "aria-label": ariaLabel,
        "data-level": usageLevel(quota),
      },
    },
    text,
  );
}
