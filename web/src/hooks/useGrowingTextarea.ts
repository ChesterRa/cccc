import { useCallback, useEffect, useLayoutEffect, type RefObject } from "react";

/**
 * A box that grows with its text from its starting rows up to its max-height, then scrolls
 * inside, so a long answer stays readable while it is written. `text` is what the box shows;
 * `layout` changes whenever the box can appear, go or move, so its watch starts again.
 */
export function useGrowingTextarea(
  ref: RefObject<HTMLTextAreaElement | null>,
  text: string,
  layout: string,
): void {
  const fit = useCallback(() => {
    const node = ref.current;
    if (!node) return;
    node.style.height = "auto";
    const style = window.getComputedStyle(node);
    const borders =
      (Number.parseFloat(style.borderTopWidth) || 0) +
      (Number.parseFloat(style.borderBottomWidth) || 0);
    const natural = node.scrollHeight + borders;
    const max = Number.parseFloat(style.maxHeight);
    node.style.height = `${Number.isFinite(max) ? Math.min(natural, max) : natural}px`;
  }, [ref]);
  useLayoutEffect(fit, [fit, text, layout]);
  // A narrower box wraps the same text onto more lines (a turned phone, a side panel),
  // so it fits again when its width changes, and once the layout and fonts settle after
  // it appears; its own height changes are ignored.
  useEffect(() => {
    const node = ref.current;
    if (!node) return;
    let cancelled = false;
    void document.fonts?.ready.then(() => {
      if (!cancelled) fit();
    });
    if (typeof ResizeObserver === "undefined") {
      return () => {
        cancelled = true;
      };
    }
    let width = -1;
    let frame = 0;
    // Fit on the next frame: resizing the observed box inside its own callback leaves
    // WebKit with an undelivered notification (a "loop" error).
    const observer = new ResizeObserver(() => {
      if (node.clientWidth === width) return;
      width = node.clientWidth;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(fit);
    });
    observer.observe(node);
    return () => {
      cancelled = true;
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [fit, ref, layout]);
}
