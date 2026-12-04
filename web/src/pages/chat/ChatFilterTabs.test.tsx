// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import type { ChatFilter } from "../../stores/useUIStore";
import { ChatFilterTabs } from "./ChatFilterTabs";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

function Fixture({ pinned = { count: null } }: { pinned?: { count: number | null } | null }) {
  const [filter, setFilter] = useState<ChatFilter>("all");
  return (
    <ChatFilterTabs filter={filter} onChange={setFilter} pinned={pinned} isSmallScreen={false} />
  );
}

it("offers Pinned after All with its count, and not where pins are unavailable", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const render = (pinned: { count: number | null } | null) =>
    act(async () => root.render(<Fixture pinned={pinned} />));
  const labels = () => [...host.querySelectorAll("button")].map((button) => button.textContent);
  try {
    await render({ count: 3 });
    expect(labels()).toEqual(["filterAll", "filterPinned3", "filterAttachments", "filterUser"]);
    await render({ count: 0 });
    expect(labels()[1]).toBe("filterPinned");
    await render(null);
    expect(labels()).toEqual(["filterAll", "filterAttachments", "filterUser"]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("fades an edge that has more tabs past it", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Fixture />));
    const strip = host.firstElementChild as HTMLDivElement;
    expect(strip.dataset.moreAfter).toBeUndefined();
    // A phone shows 200 of the strip's 320 pixels.
    Object.defineProperty(strip, "clientWidth", { configurable: true, value: 200 });
    Object.defineProperty(strip, "scrollWidth", { configurable: true, value: 320 });
    const scrollTo = async (left: number) => {
      strip.scrollLeft = left;
      await act(async () => strip.dispatchEvent(new Event("scroll")));
    };
    await scrollTo(0);
    expect([strip.dataset.moreBefore, strip.dataset.moreAfter]).toEqual([undefined, "true"]);
    await scrollTo(60);
    expect([strip.dataset.moreBefore, strip.dataset.moreAfter]).toEqual(["true", "true"]);
    await scrollTo(120);
    expect([strip.dataset.moreBefore, strip.dataset.moreAfter]).toEqual(["true", undefined]);
    // Two pixels of a tab's padding past the edge hide nothing worth a fade.
    Object.defineProperty(strip, "scrollWidth", { configurable: true, value: 202 });
    await scrollTo(0);
    expect([strip.dataset.moreBefore, strip.dataset.moreAfter]).toEqual([undefined, undefined]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("brings a tab clear of the fade on keyboard focus, but not on a pointer's press", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const matches = Element.prototype.matches;
  let keyboard = false;
  // happy-dom treats :focus-visible as :focus; the browser tells a key from a press.
  vi.spyOn(Element.prototype, "matches").mockImplementation(function (
    this: Element,
    selector: string,
  ) {
    return selector === ":focus-visible" ? keyboard : matches.call(this, selector);
  });
  try {
    await act(async () => root.render(<Fixture />));
    const tabs = host.firstElementChild as HTMLDivElement;
    Object.defineProperty(tabs, "clientWidth", { configurable: true, value: 200 });
    tabs.getBoundingClientRect = () => ({ left: 0, right: 200 }) as DOMRect;
    // The last tab sits partly under the right fade.
    const last = Array.from(tabs.querySelectorAll<HTMLButtonElement>("button")).at(-1)!;
    last.getBoundingClientRect = () => ({ left: 170, right: 230 }) as DOMRect;

    // Pressed with a pointer, the tab stays under it until the click completes.
    tabs.scrollLeft = 0;
    await act(async () => last.focus());
    expect(tabs.scrollLeft).toBe(0);
    await act(async () => last.blur());

    keyboard = true;
    await act(async () => last.focus());
    expect(tabs.scrollLeft).toBeGreaterThan(0);
  } finally {
    vi.restoreAllMocks();
    await act(async () => root.unmount());
    host.remove();
  }
});
