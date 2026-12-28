// Light/dark theme controller for Alder Creek Acoustics Lab.
// Toggles `data-theme="light" | "dark"` and `colorScheme` on <html> so both
// CSS `light-dark()` tokens and `.themed.--light` / `.themed.--dark` PNGs swap
// instantaneously with zero flash.

const STORAGE_KEY = "alder-creek-theme";
const root = document.documentElement;
const button = document.getElementById("theme-toggle") as HTMLButtonElement | null;

type Theme = "light" | "dark";

function systemTheme(): Theme {
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function readSaved(): Theme | null {
  try {
    const val = localStorage.getItem(STORAGE_KEY);
    return val === "light" || val === "dark" ? val : null;
  } catch {
    return null;
  }
}

function currentTheme(): Theme {
  const attr = root.dataset.theme;
  if (attr === "light" || attr === "dark") return attr;
  return systemTheme();
}

function applyTheme(theme: Theme, persist: boolean): void {
  root.dataset.theme = theme;
  root.style.colorScheme = theme;
  if (persist) {
    try {
      localStorage.setItem(STORAGE_KEY, theme);
    } catch {
      // Sandboxed preview iframes may disallow localStorage.
    }
  }
  syncButton(theme);
}

function syncButton(theme: Theme): void {
  if (!button) return;
  const isDark = theme === "dark";
  button.setAttribute("aria-pressed", String(isDark));
  button.textContent = isDark ? "☀ Light Mode" : "☾ Dark Mode";
}

const saved = readSaved();
if (saved) {
  applyTheme(saved, false);
} else {
  syncButton(currentTheme());
}

button?.addEventListener("click", () => {
  const next: Theme = currentTheme() === "dark" ? "light" : "dark";
  applyTheme(next, true);
});
