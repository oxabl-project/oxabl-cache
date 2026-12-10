import { Meter, MeterTrack, MeterIndicator } from '@ui-sdk/react/meter';
import { formatBytes } from './format';

export interface Quota {
    /** The hard quota in force. */
    readonly hard_bytes: number;
    /** The cache's own hard quota; `null` while it follows the tenant's. */
    readonly own_hard_bytes: number | null;
    readonly live_bytes: number;
    readonly pending_bytes: number;
    readonly stored_bytes: number;
    readonly reclaimable_bytes: number;
}

/** How close a cache is to its hard quota: `ok` below 80%, `warn` from 80%, `full` at the quota. */
export type UsageLevel = 'ok' | 'warn' | 'full';

/** A cache is `warn` from this share of its hard quota, as the fraction `4/5`. */
const WARN_NUMERATOR = 4;
const WARN_DENOMINATOR = 5;

/**
 * Whole numbers only, so a cache at exactly 80% or 100% lands on the same side everywhere. Pending
 * bytes count towards `full` and not towards `warn`: the bar draws the live bytes, and a colour
 * that disagrees with the bar's length would read as a mistake.
 */
export function usageLevel(quota: Quota): UsageLevel {
    if (quota.live_bytes + quota.pending_bytes >= quota.hard_bytes) {
        return 'full';
    }
    return quota.live_bytes * WARN_DENOMINATOR >= quota.hard_bytes * WARN_NUMERATOR ? 'warn' : 'ok';
}

/** The live bytes against the hard quota, as a filled bar with its words beside it. */
export default function UsageMeter({ quota, name }: { quota: Quota; name: string }) {
    const label = `${formatBytes(quota.live_bytes)} of ${formatBytes(quota.hard_bytes)}`;
    if (quota.hard_bytes === 0) {
        return <span>{label}</span>;
    }

    return (
        <span className="flex items-center gap-2">
            <Meter
                value={Math.min(quota.live_bytes, quota.hard_bytes)}
                max={quota.hard_bytes}
                aria-label={`Live bytes of ${name}`}
                data-usage=""
                data-level={usageLevel(quota)}
            >
                <MeterTrack>
                    <MeterIndicator />
                </MeterTrack>
            </Meter>
            <span>{label}</span>
        </span>
    );
}
