const UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'] as const;
const UNIT_STEP = 1024;

export function formatBytes(bytes: number): string {
    let value = bytes;
    let unit = 0;
    while (value >= UNIT_STEP && unit < UNITS.length - 1) {
        value /= UNIT_STEP;
        unit += 1;
    }
    const digits = unit === 0 || value >= 100 ? 0 : 1;
    return `${value.toFixed(digits)} ${UNITS[unit] ?? 'B'}`;
}

/** `2026-11-30 12:00 UTC` for unix seconds. */
export function formatInstant(seconds: number): string {
    const iso = new Date(seconds * 1000).toISOString();
    return `${iso.slice(0, 10)} ${iso.slice(11, 16)} UTC`;
}

/** How far a time is from now, in words: `in 3 days`, `2 hours ago`. */
export function formatRelative(seconds: number, nowSeconds: number): string {
    const delta = seconds - nowSeconds;
    const magnitude = Math.abs(delta);
    const steps: readonly (readonly [number, string])[] = [
        [86_400, 'day'],
        [3_600, 'hour'],
        [60, 'minute'],
    ];
    for (const [length, name] of steps) {
        if (magnitude >= length) {
            const count = Math.floor(magnitude / length);
            const text = `${String(count)} ${name}${count === 1 ? '' : 's'}`;
            return delta >= 0 ? `in ${text}` : `${text} ago`;
        }
    }
    return delta >= 0 ? 'in under a minute' : 'under a minute ago';
}

/** `2026-11-30 12:00 UTC` for a time the app sent as text (RFC 3339); the text itself when it is not one. */
export function formatTimestamp(text: string): string {
    const millis = Date.parse(text);
    return Number.isNaN(millis) ? text : formatInstant(Math.floor(millis / 1000));
}
