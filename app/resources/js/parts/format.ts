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
