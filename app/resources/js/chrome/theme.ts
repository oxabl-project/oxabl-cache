import { useSyncExternalStore } from 'react';

/** Where the page keeps the reader's explicit choice. The inline script in `app.html` reads the same key. */
export const THEME_KEY = 'oxabl-cache.theme';

/** Auto follows the system. It is stored as the absence of a choice, never as a value. */
export const THEME_MODES = ['system', 'light', 'dark'] as const;
export type ThemeMode = (typeof THEME_MODES)[number];

const SYSTEM_DARK = '(prefers-color-scheme: dark)';

export function themeModeOf(value: string | null | undefined): ThemeMode | null {
    return THEME_MODES.find((mode) => mode === value) ?? null;
}

export function isDark(mode: ThemeMode, systemDark: boolean): boolean {
    return mode === 'dark' || (mode === 'system' && systemDark);
}

function storageOrNull(): Storage | null {
    try {
        return window.sessionStorage;
    } catch {
        return null;
    }
}

function readThemeMode(): ThemeMode {
    try {
        const stored = themeModeOf(storageOrNull()?.getItem(THEME_KEY));
        return stored === 'light' || stored === 'dark' ? stored : 'system';
    } catch {
        return 'system';
    }
}

/** A refusal by the browser must not cost the reader the change itself, so it is not an error. */
function storeThemeMode(mode: ThemeMode): void {
    try {
        if (mode === 'system') {
            storageOrNull()?.removeItem(THEME_KEY);
        } else {
            storageOrNull()?.setItem(THEME_KEY, mode);
        }
    } catch {
        // The page still repaints; the choice lasts until the next load.
    }
}

function paintMetas(dark: boolean): void {
    for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
        meta.media = (meta.dataset['themeColor'] === 'dark') === dark ? 'all' : 'not all';
    }
}

function paint(mode: ThemeMode, systemDark: boolean): void {
    const dark = isDark(mode, systemDark);
    const root = document.documentElement;
    root.classList.toggle('dark', dark);
    root.dataset['themeMode'] = mode;
    root.style.colorScheme = dark ? 'dark' : 'light';
    paintMetas(dark);
}

let current: ThemeMode | null = null;
const listeners = new Set<() => void>();

function currentThemeMode(): ThemeMode {
    current ??= readThemeMode();
    return current;
}

function subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

export function chooseThemeMode(mode: ThemeMode): void {
    current = mode;
    storeThemeMode(mode);
    paint(mode, window.matchMedia(SYSTEM_DARK).matches);
    for (const listener of listeners) {
        listener();
    }
}

/**
 * Keeps the page on the system's theme while the reader's choice is Auto. The inline script has
 * already set the first paint; this makes the rest of the page agree with it.
 */
export function followSystemTheme(): () => void {
    const query = window.matchMedia(SYSTEM_DARK);
    paint(currentThemeMode(), query.matches);
    const onChange = (): void => {
        if (currentThemeMode() === 'system') {
            paint('system', query.matches);
        }
    };
    query.addEventListener('change', onChange);
    return () => {
        query.removeEventListener('change', onChange);
    };
}

export function useThemeMode(): ThemeMode {
    return useSyncExternalStore(subscribe, currentThemeMode, () => 'system');
}
