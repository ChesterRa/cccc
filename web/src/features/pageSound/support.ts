export type PageSoundSupport = "supported" | "insecure" | "unsupported";

/**
 * Whether this page can play sound alerts. Choosing one page to play them needs Web Locks, which
 * browsers offer only in a secure context (HTTPS or a local address). A storage failure is
 * reported by the preference store.
 */
export function pageSoundSupport(): PageSoundSupport {
  if (typeof window === "undefined") return "unsupported";
  if (!window.isSecureContext) return "insecure";
  const locks = (navigator as { locks?: { request?: unknown } }).locks;
  if (typeof locks?.request !== "function" || typeof Audio !== "function") return "unsupported";
  return "supported";
}
