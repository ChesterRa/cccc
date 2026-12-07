export type ResolvedTheme = "light" | "dark";

const DARK_SCHEME = "(prefers-color-scheme: dark)";

/** Resolve the automatic theme from the system's appearance setting. */
export function getAutomaticTheme(): ResolvedTheme {
  return window.matchMedia?.(DARK_SCHEME).matches ? "dark" : "light";
}

/** Keep automatic mode aligned with the system's appearance setting. */
export function subscribeToAutomaticTheme(callback: () => void): () => void {
  const scheme = window.matchMedia?.(DARK_SCHEME);
  scheme?.addEventListener("change", callback);
  return () => scheme?.removeEventListener("change", callback);
}

/** Mobile browsers tint their bars with theme-color; keep it on the current page ground. */
export function syncThemeColorMeta() {
  const meta = document.querySelector('meta[name="theme-color"]');
  if (!meta) return;
  const surface = document.body?.hasAttribute("data-lcd-scope")
    ? document.body
    : document.documentElement;
  meta.setAttribute(
    "content",
    getComputedStyle(surface).getPropertyValue("--color-body-bg").trim(),
  );
}
