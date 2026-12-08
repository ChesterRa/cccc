// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { URL as NodeURL, fileURLToPath } from "node:url";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { LATE_CLICK_MS, onPushTarget, receivePushTargets } from "./navigation";

const page = readFileSync(
  fileURLToPath(new NodeURL("../../../index.html", import.meta.url)),
  "utf8",
);
const earlyListener = [...page.matchAll(/<script>([\s\S]*?)<\/script>/g)]
  .map((match) => match[1])
  .find((code) => code.includes("__ccccTakeEarlyWorkerMessages"));

const serviceWorkerDescriptor = Object.getOwnPropertyDescriptor(navigator, "serviceWorker");
afterEach(() => {
  vi.restoreAllMocks();
  if (serviceWorkerDescriptor)
    Object.defineProperty(navigator, "serviceWorker", serviceWorkerDescriptor);
  else Reflect.deleteProperty(navigator, "serviceWorker");
});

function startReceiving() {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  receivePushTargets();
  return container;
}

function click(container: EventTarget, eventId: string, deadline: number) {
  const postMessage = vi.fn();
  const event = new MessageEvent("message", {
    data: { type: "cccc:push:open", v: 1, group_id: "g", event_id: eventId, deadline_ms: deadline },
  });
  Object.defineProperty(event, "source", {
    value: { scriptURL: new URL("/ui/push/sw.js", window.location.href).href },
  });
  Object.defineProperty(event, "ports", { value: [{ postMessage }] });
  container.dispatchEvent(event);
  return postMessage;
}

it("keeps the latest click that arrives before the page can open it, and hands it over once", () => {
  const container = startReceiving();
  const now = Date.now();
  const first = click(container, "first", now + 650);
  const second = click(container, "second", now + 651);
  // The worker stops waiting once the page has the click, even before the app is up.
  expect(first).toHaveBeenCalledExactlyOnceWith({ handled: true });
  expect(second).toHaveBeenCalledExactlyOnceWith({ handled: true });

  const handler = vi.fn();
  const stop = onPushTarget(handler);
  expect(handler).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ groupId: "g", eventId: "second" }),
  );
  stop();
  const later = vi.fn();
  onPushTarget(later)();
  expect(later).not.toHaveBeenCalled();
});

it("drops a kept click that is no longer current when the page can open it", () => {
  const container = startReceiving();
  const now = Date.now();
  click(container, "stale", now - LATE_CLICK_MS + 50);
  vi.spyOn(Date, "now").mockReturnValue(now + 100);
  const handler = vi.fn();
  onPushTarget(handler)();
  expect(handler).not.toHaveBeenCalled();
});

it("listens in index.html before the app's module script can run", () => {
  expect(earlyListener).toBeDefined();
  const at = page.indexOf(earlyListener!);
  expect(at).toBeLessThan(page.indexOf("</head>"));
  expect(at).toBeLessThan(page.indexOf('<script type="module"'));
});

it("takes over the clicks index.html kept, after which only its own listener receives", () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  new Function(earlyListener!)();
  const kept = click(container, "early", Date.now() + 650);
  // index.html only keeps the click; checking and acknowledging it is left to the app.
  expect(kept).not.toHaveBeenCalled();
  const remove = vi.spyOn(container, "removeEventListener");
  receivePushTargets();
  expect(remove).toHaveBeenCalledOnce();
  expect(window.__ccccTakeEarlyWorkerMessages).toBeUndefined();
  expect(kept).toHaveBeenCalledExactlyOnceWith({ handled: true });

  const handler = vi.fn();
  const stop = onPushTarget(handler);
  expect(handler).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ eventId: "early" }));
  const next = click(container, "next", Date.now() + 700);
  expect(next).toHaveBeenCalledExactlyOnceWith({ handled: true });
  expect(handler).toHaveBeenCalledTimes(2);
  stop();
});
