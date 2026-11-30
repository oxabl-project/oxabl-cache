// Settles the theme before the first paint. It is an external, render-blocking script because the
// page's policy forbids an inline one. Keep the key in step with src/lib/theme.ts.
(function settleTheme() {
  let mode = "system";
  try {
    const stored = sessionStorage.getItem("oxabl-cache.theme");
    if (stored === "light" || stored === "dark") {
      mode = stored;
    }
  } catch {
    // Storage is refused: the system preference is a fine answer.
  }
  const dark =
    mode === "dark" || (mode === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  const root = document.documentElement;
  if (dark) {
    root.classList.add("dark");
  }
  root.dataset["themeMode"] = mode;
  root.style.colorScheme = dark ? "dark" : "light";
})();
