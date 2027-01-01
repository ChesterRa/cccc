// A one-time sign-in link carries its code in the fragment, `/ui/#login=wlg_<32 hex>`.
// The URL fragment is omitted from the HTTP request; the page redeems it only after a choice.
const FRAGMENT_PREFIX = "#login=";
const CODE_PATTERN = /^wlg_[0-9a-f]{32}$/;

/** `code` is null when the fragment holds no well-formed code; such a link reads as expired. */
export type LoginLink = { code: string | null };

/**
 * Take a sign-in code out of the address at once, before code that copies the address
 * (tab links, message links, the reload after signing out) can carry it elsewhere.
 */
export function takeLoginLink(): LoginLink | null {
  const { hash, pathname, search } = window.location;
  if (!hash.startsWith(FRAGMENT_PREFIX)) return null;
  try {
    window.history.replaceState(window.history.state, "", `${pathname}${search}`);
  } catch {
    // The server still accepts the code only once.
  }
  const code = hash.slice(FRAGMENT_PREFIX.length);
  return { code: CODE_PATTERN.test(code) ? code : null };
}
