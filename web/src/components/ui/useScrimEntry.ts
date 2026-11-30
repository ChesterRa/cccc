import { useLayoutEffect, useRef } from "react";

let showing = 0;
let lastHiddenAt = Number.NEGATIVE_INFINITY;

/** A scrim that replaces another one within this window keeps the room dark. */
const HANDOFF_MS = 50;

/**
 * Marks a scrim with data-scrim-enter only when no other scrim was showing a moment ago, so
 * the colour fades in once when a layer opens over the page and never flashes lighter when one
 * layer replaces another or stacks on top. React runs every layout cleanup of a commit before
 * its new layout effects, so a layer that closes in the same commit as another opens is seen
 * as just hidden. The attribute is written before the first paint and removed when the fade
 * ends, so turning motion back on while a layer stays open (the phone menu holds the motion
 * setting) does not fade it again; with motion off at opening it is never written.
 *
 * Every scrim the user can see must call this while it shows and stop when it hides (unmount
 * or open=false); one that stays counted would stop every later scrim from fading in. Only a
 * rendered node counts, and a hidden or click-through overlay should not call it.
 */
export function useScrimEntry<T extends HTMLElement>(open = true) {
  const ref = useRef<T>(null);
  useLayoutEffect(() => {
    const node = ref.current;
    if (!open || !node) return;
    const fresh =
      showing === 0 &&
      performance.now() - lastHiddenAt > HANDOFF_MS &&
      document.documentElement.dataset.lcdMotion !== "off";
    showing += 1;
    const settle = (event: Event) => {
      if (event.target === node) node.removeAttribute("data-scrim-enter");
    };
    if (fresh) {
      node.setAttribute("data-scrim-enter", "");
      node.addEventListener("animationend", settle);
      node.addEventListener("animationcancel", settle);
    }
    return () => {
      showing -= 1;
      lastHiddenAt = performance.now();
      node.removeEventListener("animationend", settle);
      node.removeEventListener("animationcancel", settle);
      node.removeAttribute("data-scrim-enter");
    };
  }, [open]);
  return ref;
}
