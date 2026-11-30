/** Where the page keeps the reader's explicit choice. `public/theme-init.js` reads the same key. */
export const THEME_KEY = "oxabl-cache.theme";

/** Auto follows the system. It is stored as the absence of a choice, never as a value. */
export const THEME_MODES = ["system", "light", "dark"] as const;
export type ThemeMode = (typeof THEME_MODES)[number];

export function themeModeOf(value: string | null | undefined): ThemeMode | null {
  return THEME_MODES.find((mode) => mode === value) ?? null;
}

export function readThemeMode(storage: Storage): ThemeMode {
  try {
    const stored = themeModeOf(storage.getItem(THEME_KEY));
    return stored === "light" || stored === "dark" ? stored : "system";
  } catch {
    return "system";
  }
}

/** A refusal by the browser must not cost the reader the change itself, so it is not an error. */
export function storeThemeMode(storage: Storage, mode: ThemeMode): void {
  try {
    if (mode === "system") {
      storage.removeItem(THEME_KEY);
    } else {
      storage.setItem(THEME_KEY, mode);
    }
  } catch {
    // The page still repaints; the choice lasts until the next load.
  }
}

export function isDark(mode: ThemeMode, systemDark: boolean): boolean {
  return mode === "dark" || (mode === "system" && systemDark);
}

/** The mode a keyboard arrow moves to from `mode`, wrapping at both ends. */
export function stepThemeMode(mode: ThemeMode, step: 1 | -1): ThemeMode {
  const count = THEME_MODES.length;
  const next = THEME_MODES[(THEME_MODES.indexOf(mode) + step + count) % count];
  return next ?? "system";
}
