// @vitest-environment happy-dom
import { act, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { observeScrollEdges, scrollEdges, useScrollEdges } from "./useScrollEdges";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
afterEach(() => document.body.replaceChildren());

function scroller(size: { whole: number; shown: number; moved?: number }) {
  const element = document.createElement("div");
  const now = { moved: 0, ...size };
  const read = { scrollWidth: "whole", clientWidth: "shown", scrollLeft: "moved" } as const;
  for (const [key, from] of Object.entries(read) as [keyof typeof read, keyof typeof now][]) {
    Object.defineProperty(element, key, { get: () => now[from], configurable: true });
  }
  document.body.append(element);
  return { element, now };
}

it("says which side still hides something, within two pixels", () => {
  const { element, now } = scroller({ whole: 500, shown: 300 });
  expect(scrollEdges(element)).toEqual([false, true]);
  now.moved = 80;
  expect(scrollEdges(element)).toEqual([true, true]);
  now.moved = 198.5;
  expect(scrollEdges(element)).toEqual([true, false]);
  // A right-to-left scroller counts down from zero.
  now.moved = -120;
  expect(scrollEdges(element)).toEqual([true, true]);
  now.whole = 301;
  now.moved = 0;
  expect(scrollEdges(element)).toEqual([false, false]);
});

it("reports again on a scroll and when a child is added, without anything being resized", async () => {
  const { element, now } = scroller({ whole: 300, shown: 300 });
  const report = vi.fn();
  const stop = observeScrollEdges(element, report);
  expect(report.mock.lastCall).toEqual([false, false]);

  // One more key makes the row overflow: nothing was scrolled and no old child changed size.
  now.whole = 380;
  element.append(document.createElement("button"));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(report.mock.lastCall).toEqual([false, true]);

  now.moved = 80;
  element.dispatchEvent(new Event("scroll"));
  expect(report.mock.lastCall).toEqual([true, false]);

  stop();
  const calls = report.mock.calls.length;
  now.moved = 0;
  element.dispatchEvent(new Event("scroll"));
  expect(report).toHaveBeenCalledTimes(calls);
});

it("marks the scroller a component renders and clears the marks when it goes", () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let show: (on: boolean) => void = () => {};
  function Row() {
    const ref = useRef<HTMLDivElement>(null);
    useScrollEdges(ref);
    return (
      <div
        ref={(element) => {
          ref.current = element;
          if (!element) return;
          Object.defineProperty(element, "scrollWidth", { get: () => 500, configurable: true });
          Object.defineProperty(element, "clientWidth", { get: () => 300, configurable: true });
        }}
        data-row
      />
    );
  }
  function Page() {
    const [on, setOn] = useState(true);
    show = setOn;
    return on ? <Row /> : null;
  }
  act(() => root.render(<Page />));
  const row = host.querySelector<HTMLElement>("[data-row]")!;
  expect([row.hasAttribute("data-more-start"), row.hasAttribute("data-more-end")]).toEqual([
    false,
    true,
  ]);
  act(() => show(false));
  expect(row.hasAttribute("data-more-end")).toBe(false);
  act(() => root.unmount());
});
