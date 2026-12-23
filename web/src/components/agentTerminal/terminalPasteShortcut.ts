import { isApplePlatform } from "../../utils/applePlatform";

/**
 * Leaves this system's paste shortcut to the browser: xterm would send Ctrl+V to the program
 * instead. The browser's own paste event reaches xterm once for each press. It needs no
 * clipboard permission and works over plain http. xterm also reports the key's release, so only
 * the press counts. On Apple systems Ctrl+V does not paste and goes to the program.
 */
export function leavesPasteToBrowser(event: KeyboardEvent): boolean {
  if (event.type !== "keydown" || event.altKey) return false;
  // Layouts without a Latin "v" still paste with that key.
  if (event.key !== "v" && event.key !== "V" && event.keyCode !== 86) return false;
  const [held, other] = isApplePlatform()
    ? [event.metaKey, event.ctrlKey]
    : [event.ctrlKey, event.metaKey];
  if (!held || other) return false;
  // Holding the keys down must not run a command again and again.
  if (event.repeat) event.preventDefault();
  return true;
}
