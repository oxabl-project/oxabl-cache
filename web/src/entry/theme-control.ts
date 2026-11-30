import {
  isDark,
  readThemeMode,
  stepThemeMode,
  storeThemeMode,
  type ThemeMode,
  themeModeOf,
} from "../lib/theme.ts";

const SYSTEM_DARK = "(prefers-color-scheme: dark)";

function controls(): HTMLElement[] {
  return [...document.querySelectorAll<HTMLElement>("[data-theme-control]")];
}

function modeButtons(group: ParentNode): HTMLButtonElement[] {
  return [...group.querySelectorAll<HTMLButtonElement>("[data-theme-value]")];
}

function paintMetas(dark: boolean): void {
  for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
    meta.media = (meta.dataset["themeColor"] === "dark") === dark ? "all" : "not all";
  }
}

function paint(mode: ThemeMode, systemDark: boolean): void {
  const dark = isDark(mode, systemDark);
  const root = document.documentElement;
  root.classList.toggle("dark", dark);
  root.dataset["themeMode"] = mode;
  root.style.colorScheme = dark ? "dark" : "light";
  paintMetas(dark);
  for (const group of controls()) {
    for (const button of modeButtons(group)) {
      const active = button.dataset["themeValue"] === mode;
      button.setAttribute("aria-checked", String(active));
      button.tabIndex = active ? 0 : -1;
    }
  }
}

function arrowStep(key: string): 1 | -1 | 0 {
  if (key === "ArrowRight" || key === "ArrowDown") {
    return 1;
  }
  return key === "ArrowLeft" || key === "ArrowUp" ? -1 : 0;
}

function wire(group: HTMLElement, storage: Storage, query: MediaQueryList): void {
  const select = (mode: ThemeMode): void => {
    storeThemeMode(storage, mode);
    paint(mode, query.matches);
  };
  group.addEventListener("click", (event) => {
    const target = event.target instanceof Element ? event.target : null;
    const mode = themeModeOf(
      target?.closest<HTMLElement>("[data-theme-value]")?.dataset["themeValue"],
    );
    if (mode !== null) {
      select(mode);
    }
  });
  group.addEventListener("keydown", (event) => {
    const step = arrowStep(event.key);
    if (step === 0) {
      return;
    }
    event.preventDefault();
    const next = stepThemeMode(readThemeMode(storage), step);
    select(next);
    modeButtons(group)
      .find((button) => button.dataset["themeValue"] === next)
      ?.focus();
  });
}

/** Wires every theme control on the page. The head script has already set the first paint. */
export function startThemeControls(storage: Storage): void {
  const query = window.matchMedia(SYSTEM_DARK);
  for (const group of controls()) {
    wire(group, storage, query);
  }
  paint(readThemeMode(storage), query.matches);
  // The reader changed the system, not the page, so following it breaks no law of the design.
  query.addEventListener("change", () => {
    if (readThemeMode(storage) === "system") {
      paint("system", query.matches);
    }
  });
}
