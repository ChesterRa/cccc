import { useLayoutEffect, useState, type RefObject } from "react";

/** Frames in a row with nothing moving before a newly opened view is shown. */
export const OPENING_STILL_FRAMES = 4;
/** A view that never comes to rest is shown anyway after this long. */
export const OPENING_LIMIT_MS = 900;

export type OpeningSample = { scrollTop: number; scrollHeight: number; rows: number };

/**
 * Whether a newly opened message view has come to rest: the last frames all measured the
 * same place and size. A view that is still waiting for its messages has not.
 */
export function openingAtRest(samples: readonly OpeningSample[], waiting: boolean): boolean {
  if (waiting || samples.length < OPENING_STILL_FRAMES) return false;
  const recent = samples.slice(-OPENING_STILL_FRAMES);
  const last = recent[recent.length - 1]!;
  return recent.every(
    (sample) =>
      sample.scrollTop === last.scrollTop &&
      sample.scrollHeight === last.scrollHeight &&
      sample.rows === last.rows,
  );
}

/**
 * True while a message view opens. A conversation opened for the first time draws its
 * messages from the top, measures them, then moves to its place in a few steps; shown as it
 * happens, that reads as the list flashing and jumping. The view is kept veiled until it has
 * stopped moving (or a short limit passes) and is then shown once, where it will stay.
 *
 * It only watches: it never scrolls or changes what the list does. `waiting` is true while
 * the view has no messages yet and is still reading them.
 */
export function useOpeningVeil(
  scrollerRef: RefObject<HTMLElement | null>,
  waiting: boolean,
): boolean {
  const [opening, setOpening] = useState(true);
  useLayoutEffect(() => {
    if (!opening) return;
    const samples: OpeningSample[] = [];
    const started = performance.now();
    let frame = 0;
    const step = () => {
      const scroller = scrollerRef.current;
      if (scroller) {
        samples.push({
          scrollTop: scroller.scrollTop,
          scrollHeight: scroller.scrollHeight,
          rows: scroller.querySelectorAll("[data-lcd-row]").length,
        });
      }
      if (openingAtRest(samples, waiting) || performance.now() - started >= OPENING_LIMIT_MS) {
        setOpening(false);
        return;
      }
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [opening, waiting, scrollerRef]);
  return opening;
}
