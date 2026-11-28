// @vitest-environment happy-dom
import { act, useRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import {
  OPENING_LIMIT_MS,
  OPENING_STILL_FRAMES,
  openingAtRest,
  useOpeningVeil,
  type OpeningSample,
} from "./useOpeningVeil";

const at = (scrollTop: number, scrollHeight = 5000, rows = 12): OpeningSample => ({
  scrollTop,
  scrollHeight,
  rows,
});

it("is at rest only once the last frames all measured the same place and size", () => {
  const still = Array.from({ length: OPENING_STILL_FRAMES }, () => at(4200));
  expect(openingAtRest(still, false)).toBe(true);
  // Too few frames to tell.
  expect(openingAtRest(still.slice(1), false)).toBe(false);
  // Still moving to its place, still growing as rows are measured, still drawing rows.
  expect(openingAtRest([...still.slice(1), at(4600)], false)).toBe(false);
  expect(openingAtRest([...still.slice(1), at(4200, 5400)], false)).toBe(false);
  expect(openingAtRest([...still.slice(1), at(4200, 5000, 18)], false)).toBe(false);
  // Earlier movement does not count once the view has stopped.
  expect(openingAtRest([at(0), at(2900), ...still], false)).toBe(true);
  // An empty view that is still reading its messages is not at rest, however still.
  expect(
    openingAtRest(
      Array.from({ length: 8 }, () => at(0, 0, 0)),
      true,
    ),
  ).toBe(false);
});

let host: HTMLDivElement;
let root: Root;
let frames: FrameRequestCallback[];
let now: number;
let place: { scrollTop: number; scrollHeight: number };

function Probe({ waiting }: { waiting: boolean }) {
  const scroller = useRef<HTMLDivElement>(null);
  const opening = useOpeningVeil(scroller, waiting);
  return <div ref={scroller} data-opening={opening ? "yes" : "no"} />;
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  frames = [];
  now = 0;
  place = { scrollTop: 0, scrollHeight: 0 };
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => frames.push(callback));
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
  vi.spyOn(performance, "now").mockImplementation(() => now);
  vi.spyOn(HTMLElement.prototype, "scrollTop", "get").mockImplementation(() => place.scrollTop);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(
    () => place.scrollHeight,
  );
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** Runs the frames due now, as one browser frame would. */
async function frame(ms = 16) {
  now += ms;
  const due = frames.splice(0);
  await act(async () => due.forEach((callback) => callback(now)));
}
const opening = () => host.firstElementChild?.getAttribute("data-opening");

it("keeps a newly opened view veiled while it moves to its place, then shows it once", async () => {
  await act(async () => root.render(<Probe waiting={false} />));
  expect(opening()).toBe("yes");
  // Drawn from the top, then moved down in steps as its rows are measured.
  for (const [scrollTop, scrollHeight] of [
    [0, 3000],
    [2900, 3600],
    [5400, 6100],
    [7300, 8000],
  ]) {
    place = { scrollTop, scrollHeight };
    await frame();
    expect(opening()).toBe("yes");
  }
  // In place: shown after the still frames, and it stays shown.
  for (let i = 1; i < OPENING_STILL_FRAMES; i += 1) await frame();
  expect(opening()).toBe("no");
  place = { scrollTop: 0, scrollHeight: 8000 };
  await frame();
  expect(opening()).toBe("no");
});

it("waits for a view that is still reading its messages, but never past the limit", async () => {
  await act(async () => root.render(<Probe waiting />));
  for (let i = 0; i < OPENING_STILL_FRAMES * 3; i += 1) await frame();
  expect(opening()).toBe("yes");
  await frame(OPENING_LIMIT_MS);
  expect(opening()).toBe("no");
});
