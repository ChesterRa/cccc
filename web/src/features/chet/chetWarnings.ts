/**
 * Warnings that only report what CCCC already did, such as opening a new session after a
 * Runtime change the user confirmed. They are shown, but Chet does not need the user for them.
 */
const NOTICE_ONLY_WARNINGS = new Set(["analyst_configuration_started_new_session"]);

export function chetWarningNeedsUser(code: string | null | undefined): boolean {
  const normalized = String(code || "")
    .trim()
    .toLowerCase();
  return Boolean(normalized) && !NOTICE_ONLY_WARNINGS.has(normalized);
}
