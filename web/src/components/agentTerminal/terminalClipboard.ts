import type { Terminal } from "@xterm/xterm";

import { isApplePlatform } from "../../utils/applePlatform";
import { copyTextToClipboard } from "../../utils/copy";

/** Whether this is the system's own shortcut for the letter: Command on Apple, Ctrl elsewhere. */
function isShortcut(event: KeyboardEvent, letter: "c" | "v", apple: boolean): boolean {
  const [held, other] = apple ? [event.metaKey, event.ctrlKey] : [event.ctrlKey, event.metaKey];
  if (!held || other || event.altKey) return false;
  // Layouts without the Latin letter still use its key.
  return event.key.toLowerCase() === letter || event.keyCode === (letter === "c" ? 67 : 86);
}

/**
 * Copy and paste for a terminal, by keyboard and by right-click. On Apple systems Ctrl+C and
 * Ctrl+V are not shortcuts, so they go to the program. Returns the cleanup.
 */
export function attachTerminalClipboard(terminal: Terminal): () => void {
  // Blank cells can be selected too, and hold nothing to copy.
  const hasText = () => terminal.getSelection().trim() !== "";
  const selection = () =>
    JSON.stringify([terminal.getSelection(), terminal.getSelectionPosition()]);
  const copy = async (dismiss: boolean) => {
    const copied = selection();
    const done = await copyTextToClipboard(terminal.getSelection());
    // Text selected meanwhile is not the copied one, and stays.
    if (done && dismiss && selection() === copied) terminal.clearSelection();
  };

  // Whether the C now held down is a copy. Its repeats must not interrupt the program.
  let copying = false;
  terminal.attachCustomKeyEventHandler((event) => {
    // xterm also reports the key's release, which must not repeat the action.
    if (event.type !== "keydown") return true;
    const apple = isApplePlatform();
    if (isShortcut(event, "v", apple)) {
      // xterm would send Ctrl+V to the program. The browser's own paste event reaches xterm once,
      // needs no clipboard permission and works over plain http. Holding the keys must not run a
      // command again and again.
      if (event.repeat) event.preventDefault();
      return false;
    }
    if (isShortcut(event, "c", apple)) {
      if (!event.repeat) copying = event.shiftKey || hasText();
      // Ctrl+C with nothing to copy interrupts the program. Once it has copied, the selection
      // goes, so that the next one interrupts.
      if (!copying) return true;
      // Browsers open their developer tools with Ctrl+Shift+C.
      event.preventDefault();
      if (!event.repeat && hasText()) void copy(!apple && !event.shiftKey);
      return false;
    }
    return true;
  });

  const onContextMenu = (event: MouseEvent) => {
    if (!hasText()) return;
    event.preventDefault();
    void copy(false);
  };
  const element = terminal.element;
  element?.addEventListener("contextmenu", onContextMenu);
  return () => element?.removeEventListener("contextmenu", onContextMenu);
}
