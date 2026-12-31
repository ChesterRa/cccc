import { useLayoutEffect, type RefObject } from "react";

export type ScrollDirection = "horizontal" | "vertical";

/** Whether a scroller still hides something before its start and after its end. */
export function scrollEdges(
  element: HTMLElement,
  direction: ScrollDirection = "horizontal",
): [start: boolean, end: boolean] {
  const tolerance = 2;
  const horizontal = direction === "horizontal";
  // A right-to-left scroller counts down from zero.
  const moved = Math.abs(horizontal ? element.scrollLeft : element.scrollTop);
  const shown = horizontal ? element.clientWidth : element.clientHeight;
  const whole = horizontal ? element.scrollWidth : element.scrollHeight;
  return [moved > tolerance, moved + shown < whole - tolerance];
}

/**
 * Reports {@link scrollEdges} now and whenever it can change: on scrolling, when the scroller
 * or one of its children changes size, and when a child is added or removed, which can turn a
 * row that fitted into one that overflows without anything being resized or scrolled.
 * Returns what stops the watching.
 */
export function observeScrollEdges(
  element: HTMLElement,
  report: (start: boolean, end: boolean) => void,
  direction: ScrollDirection = "horizontal",
): () => void {
  const check = () => report(...scrollEdges(element, direction));
  check();
  element.addEventListener("scroll", check, { passive: true });
  let sizes: ResizeObserver | null = null;
  const watchSizes = () => {
    if (typeof ResizeObserver === "undefined") return;
    sizes = new ResizeObserver(check);
    sizes.observe(element);
    for (const child of Array.from(element.children)) sizes.observe(child);
  };
  watchSizes();
  if (!sizes) window.addEventListener("resize", check);
  const children =
    typeof MutationObserver === "undefined"
      ? null
      : new MutationObserver(() => {
          check();
          if (sizes) {
            sizes.disconnect();
            watchSizes();
          }
        });
  children?.observe(element, { childList: true });
  return () => {
    element.removeEventListener("scroll", check);
    window.removeEventListener("resize", check);
    sizes?.disconnect();
    children?.disconnect();
  };
}

const mark = (element: HTMLElement, name: string, on: boolean) => {
  if (on) element.setAttribute(name, "");
  else element.removeAttribute(name);
};

/**
 * For a sideways scroller that keeps its own place in the page: says on it which side still
 * hides something, as `data-more-start` and `data-more-end`, and the style shades that edge.
 * A row cut exactly between two items no longer looks complete.
 */
export function useScrollEdges(ref: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const stop = observeScrollEdges(element, (start, end) => {
      mark(element, "data-more-start", start);
      mark(element, "data-more-end", end);
    });
    return () => {
      stop();
      element.removeAttribute("data-more-start");
      element.removeAttribute("data-more-end");
    };
  }, [ref]);
}
