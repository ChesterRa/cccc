const PRELOAD_RELOAD_KEY = "cccc_vite_preload_reload_at";
const PRELOAD_RELOAD_COOLDOWN_MS = 15_000;
const DYNAMIC_IMPORT_ERROR_PATTERNS = [
  "failed to fetch dynamically imported module",
  "error loading dynamically imported module",
  "importing a module script failed",
  // Vite's own words when a part's style sheet is the file that failed.
  "unable to preload css for",
];

export function isDynamicImportError(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error || "");
  const normalized = message.trim().toLowerCase();
  return DYNAMIC_IMPORT_ERROR_PATTERNS.some((pattern) => normalized.includes(pattern));
}

export function claimVitePreloadReload(storage?: Storage, now: number = Date.now()): boolean {
  try {
    // Reading the property itself can throw when the browser denies storage.
    storage ??= window.sessionStorage;
    const previous = Number(storage.getItem(PRELOAD_RELOAD_KEY));
    if (Number.isFinite(previous) && previous > 0 && now - previous < PRELOAD_RELOAD_COOLDOWN_MS) {
      return false;
    }
    storage.setItem(PRELOAD_RELOAD_KEY, String(now));
  } catch {
    return false;
  }
  return true;
}

/** A failed dynamic import is handled by `reload`, which decides whether to reload now. */
export function recoverDynamicImportError(error: unknown, reload: () => void): boolean {
  if (!isDynamicImportError(error)) return false;
  reload();
  return true;
}

/** Marks each preload link whose file does not load, for refetchFailedPreloads. */
export function markFailedPreloads(): void {
  // The error of a link does not bubble, so this sees it on its way down.
  const mark = ({ target }: Event) => {
    if (target instanceof HTMLLinkElement) target.dataset.failed = "";
  };
  window.addEventListener("error", mark, true);
}

/**
 * Safari goes on failing a script whose preload failed, in the reloaded page too, without asking
 * for it again. Fetching the file once in another way makes it ask, whatever the answer.
 */
export async function refetchFailedPreloads(timeoutMs: number): Promise<void> {
  const failed = document.querySelectorAll<HTMLLinkElement>(
    'link[rel="modulepreload"][data-failed]',
  );
  const signal = AbortSignal.timeout(timeoutMs);
  await Promise.allSettled(Array.from(failed, ({ href }) => fetch(href, { signal })));
}
