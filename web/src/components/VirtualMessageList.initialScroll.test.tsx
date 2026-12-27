// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { LedgerEvent } from "../types";
import type { VirtualMessageListProps } from "./virtualMessageList/types";
import { VirtualMessageList } from "./VirtualMessageList";

// The opening place, bottom follow and anchor restoration run for real here; only rendering
// and unrelated follow hooks are stubbed.
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
const { recordedSize, virtualizerCalls, scrollToBottom } = vi.hoisted(() => ({
  virtualizerCalls: [] as boolean[],
  scrollToBottom: vi.fn(),
  recordedSize: { ref: null as { current: number } | null },
}));
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: (options: { enabled: boolean }) => {
    virtualizerCalls.push(options.enabled);
    return {
      getVirtualItems: () => [],
      getTotalSize: () => 0,
      measureElement: () => {},
      scrollToIndex: () => {},
      scrollToOffset: () => {},
    };
  },
}));
vi.mock("./virtualMessageList/useVirtualMessageMetadata", () => ({
  useVirtualMessageMetadata: () => ({
    messageTextById: new Map(),
    agentStateById: new Map(),
    actorById: new Map(),
    displayNameMap: new Map(),
  }),
}));
vi.mock("./virtualMessageList/MessageRows", () => ({
  MessageRows: ({
    messages,
    contentRef,
    effectiveHighlightEventId,
  }: {
    messages: LedgerEvent[];
    contentRef: React.Ref<HTMLDivElement>;
    effectiveHighlightEventId?: string;
  }) => (
    <div ref={contentRef}>
      {messages.map((message) => (
        <div
          key={String(message.id)}
          data-message-row="true"
          data-message-id={String(message.id)}
          data-highlighted={effectiveHighlightEventId === message.id || undefined}
        />
      ))}
    </div>
  ),
}));
vi.mock("./virtualMessageList/useBottomScrollController", () => ({
  useBottomScrollController: () => ({ activeRequestRef: { current: null }, scrollToBottom }),
}));
vi.mock("./virtualMessageList/useMessageTailAutoFollow", () => ({
  useMessageTailAutoFollow: (options: { previousContentSizeRef: { current: number } }) => {
    recordedSize.ref = options.previousContentSizeRef;
  },
}));
vi.mock("./virtualMessageList/useViewChangeAutoFollow", () => ({
  useViewChangeAutoFollow: () => {},
}));
vi.mock("./virtualMessageList/useSendScrollRequestLifecycle", () => ({
  useSendScrollRequestLifecycle: () => {},
}));
vi.mock("./virtualMessageList/useReplyTargetNavigation", () => ({
  useReplyTargetNavigation: () => ({
    replyJumpHighlightId: "",
    replyJumpNotice: "",
    openReplyTarget: () => {},
    cancelReplyRead: () => {},
  }),
}));

// Observers are kept so a test can report the viewport resized; nothing reports on its own.
const observers: Array<{ callback: ResizeObserverCallback; targets: Element[] }> = [];
class FakeResizeObserver {
  private readonly record: { callback: ResizeObserverCallback; targets: Element[] };
  constructor(callback: ResizeObserverCallback) {
    this.record = { callback, targets: [] };
    observers.push(this.record);
  }
  observe(target: Element) {
    this.record.targets.push(target);
  }
  disconnect() {
    this.record.targets.length = 0;
  }
}
/** Reports a size change to the observers watching the scroller itself. */
function resizeViewport(scroller: Element) {
  for (const observer of observers) {
    if (observer.targets.includes(scroller)) observer.callback([], {} as ResizeObserver);
  }
}
/** Reports the message column laid out at a width, as when a file opens beside the chat. */
function layOutMessages(scroller: Element, width: number) {
  const entry = { contentRect: { width } } as ResizeObserverEntry;
  for (const observer of observers) {
    if (observer.targets.some((target) => target !== scroller && scroller.contains(target)))
      observer.callback([entry], {} as ResizeObserver);
  }
}
let viewportHeight = 400;
let contentHeight = 1000;
let host: HTMLDivElement;
let root: Root;
const frames = new Map<number, FrameRequestCallback>();
let nextFrame = 1;
const restores: Array<() => void> = [];

function flushFrames() {
  const due = [...frames.values()];
  frames.clear();
  for (const frame of due) frame(performance.now());
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.stubGlobal("ResizeObserver", FakeResizeObserver);
  const request = vi.spyOn(window, "requestAnimationFrame").mockImplementation((frame) => {
    frames.set(nextFrame, frame);
    return nextFrame++;
  });
  const cancel = vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
    frames.delete(id);
  });
  // A list taller than its view, read at the top: away from the bottom.
  contentHeight = 1000;
  const scroll = vi
    .spyOn(Element.prototype, "scrollHeight", "get")
    .mockImplementation(() => contentHeight);
  viewportHeight = 400;
  const client = vi
    .spyOn(HTMLElement.prototype, "clientHeight", "get")
    .mockImplementation(() => viewportHeight);
  restores.push(...[request, cancel, scroll, client].map((spy) => () => spy.mockRestore()));
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  frames.clear();
  observers.length = 0;
  virtualizerCalls.length = 0;
  for (const restore of restores.splice(0)) restore();
  vi.unstubAllGlobals();
});

const props = (): VirtualMessageListProps => ({
  messages: ["m1", "m2"].map((id) => ({
    id,
    kind: "chat.message",
    by: "agent",
    data: { text: id },
  })),
  actors: [],
  agentStates: [],
  taskById: new Map(),
  isDark: false,
  groupId: "g1",
  groupLabelById: {},
  viewKey: "g1:live:all:[]",
  initialScrollAnchorId: "m1",
  initialScrollAnchorOffsetPx: 40,
  highlightInitialScrollAnchor: true,
  onReply: vi.fn(),
  onShowRecipients: vi.fn(),
  showScrollButton: false,
  onScrollButtonClick: vi.fn(),
  chatUnreadCount: 0,
});
const anchorMarked = () =>
  host.querySelector('[data-message-id="m1"]')!.hasAttribute("data-highlighted");

const userPage = async (
  load: () => void,
  cursor: string | null,
  overrides: Partial<VirtualMessageListProps> = {},
) => {
  await act(async () =>
    root.render(
      <VirtualMessageList
        {...props()}
        viewKey="g1:live:user:[]"
        initialScrollAnchorId={undefined}
        hasActiveFilters
        hasMoreHistory
        isFilteredEmpty
        messages={[]}
        userHistoryCursor={cursor}
        onLoadMore={load}
        {...overrides}
      />,
    ),
  );
  await act(async () => flushFrames());
};

it("advances through empty matches by the raw cursor, once each", async () => {
  const load = vi.fn();
  for (let page = 0; page < 3; page++) {
    await userPage(load, String(page), { isLoadingHistory: true });
    expect(load).toHaveBeenCalledTimes(page);
    await userPage(load, String(page));
    expect(load).toHaveBeenCalledTimes(page + 1);
  }
  expect(host.textContent).toContain("noRecentUserMessages");
  host.querySelector("button")!.click();
  expect(load).toHaveBeenCalledTimes(4);
  await userPage(load, "2", { viewKey: "g2:live:user:[]", groupId: "g2" });
  expect(load).toHaveBeenCalledTimes(5);
});

it("leaves older results available at the automatic limit", async () => {
  const load = vi.fn();
  await userPage(load, null);
  expect(load).not.toHaveBeenCalled();
  expect(host.textContent).toContain("noRecentUserMessages");
  host.querySelector("button")!.click();
  expect(load).toHaveBeenCalledOnce();
});

it.each(["next", null])(
  "shows the newest message once a page fills the screen, also the last automatic one (%s)",
  async (cursor) => {
    const rows = { messages: props().messages, isFilteredEmpty: false };
    viewportHeight = 1000;
    await userPage(vi.fn(), "first", rows);
    for (let left = 60; left && frames.size; left--) await act(async () => flushFrames());
    expect(frames.size).toBe(0);
    scrollToBottom.mockClear();
    viewportHeight = 400;
    await userPage(vi.fn(), cursor, rows);
    expect(scrollToBottom).toHaveBeenCalled();
  },
);

it("stops on an unanswered page and leaves a manual retry, without claiming history ran out", async () => {
  const load = vi.fn();
  await userPage(load, "first");
  await userPage(load, "first", { isLoadingHistory: true });
  await userPage(load, "first");
  expect(load).toHaveBeenCalledTimes(1);
  expect(host.textContent).toContain("loadOlderResults");
  expect(host.textContent).toContain("noRecentUserMessages");
  await userPage(load, "end", { hasMoreHistory: false });
  expect(host.textContent).toContain("noResults");
  expect(host.textContent).not.toContain("loadOlderResults");
});

it("fills a short list, but leaves even a slightly scrollable one and a reader's place alone", async () => {
  const load = vi.fn();
  const rows = { messages: props().messages, isFilteredEmpty: false };
  viewportHeight = 1000;
  await userPage(load, "a", rows);
  expect(load).toHaveBeenCalledOnce();
  viewportHeight = 960;
  await userPage(load, "b", rows);
  expect(load).toHaveBeenCalledOnce();
  viewportHeight = 1000;
  await userPage(load, "c", { ...rows, viewKey: "anchor", initialScrollAnchorId: "m1" });
  expect(load).toHaveBeenCalledOnce();
  await userPage(load, "d", { ...rows, viewKey: "touch", isLoadingHistory: true });
  host.querySelector('[role="log"]')!.dispatchEvent(new Event("wheel"));
  await userPage(load, "d", { ...rows, viewKey: "touch" });
  expect(load).toHaveBeenCalledOnce();
});

it("opens on its place although the list scrolls itself before that frame", async () => {
  await act(async () => root.render(<VirtualMessageList {...props()} />));
  // As when the virtualizer applies its initial offset: a scroll away from the bottom cancels
  // pending bottom scrolls, which must not take the opening place with them.
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  await act(async () => log.dispatchEvent(new Event("scroll")));
  await act(async () => flushFrames());
  expect(anchorMarked()).toBe(true);
});

it("leaves the place to a reader who acts before that frame", async () => {
  await act(async () => root.render(<VirtualMessageList {...props()} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  await act(async () => log.dispatchEvent(new Event("wheel")));
  await act(async () => flushFrames());
  expect(anchorMarked()).toBe(false);
});

it("still yields to Shift when restoring a live anchor without an explicit target", async () => {
  await act(async () => root.render(<VirtualMessageList {...props()} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  await act(async () => {
    log.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift", bubbles: true }));
    flushFrames();
  });
  expect(anchorMarked()).toBe(false);
});

async function openingMessage() {
  await act(async () =>
    root.render(
      <VirtualMessageList
        {...props()}
        contextWindow
        initialScrollTargetId="m2"
        initialScrollAnchorId={undefined}
        highlightEventId="m2"
      />,
    ),
  );
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  const row = host.querySelector<HTMLElement>('[data-message-id="m2"]')!;
  log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
  row.getBoundingClientRect = () =>
    ({ top: 508 - log.scrollTop, bottom: 558 - log.scrollTop }) as DOMRect;
  return { log, row };
}

it.each([
  { hidden: true, onRow: false },
  { hidden: true, onRow: true },
  { hidden: false, onRow: true },
])(
  "still lands after a wake-up press before the first frame (hidden=$hidden, onRow=$onRow)",
  async ({ hidden, onRow }) => {
    const visibility = vi.spyOn(document, "hidden", "get").mockReturnValue(hidden);
    restores.push(() => visibility.mockRestore());
    const { log, row } = await openingMessage();
    const press = new PointerEvent("pointerdown", { bubbles: true, button: 0 });
    await act(async () => {
      (onRow ? row : log).dispatchEvent(press);
      visibility.mockReturnValue(false);
      document.dispatchEvent(new Event("visibilitychange"));
      flushFrames();
    });
    expect(log.scrollTop).toBe(500);
  },
);

it.each(["Shift", "Control", "Alt", "AltGraph", "Meta", "CapsLock"])(
  "still lands when the reader presses only %s on the opening list",
  async (key) => {
    const { log, row } = await openingMessage();
    await act(async () => {
      row.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
      log.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
      flushFrames();
    });
    expect(log.scrollTop).toBe(500);
  },
);

it.each([" ", "ArrowUp", "PageUp", "End"])(
  "leaves the opening position to the reader for Shift followed by %s",
  async (key) => {
    const { log } = await openingMessage();
    await act(async () => {
      for (const pressed of ["Shift", key]) {
        log.dispatchEvent(
          new KeyboardEvent("keydown", { key: pressed, shiftKey: true, bubbles: true }),
        );
      }
      flushFrames();
    });
    expect(log.scrollTop).toBe(0);
  },
);

it("keeps an earlier scroll intent when a modifier follows it", async () => {
  const { log } = await openingMessage();
  await act(async () => {
    log.dispatchEvent(new Event("wheel"));
    log.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift", bubbles: true }));
    flushFrames();
  });
  expect(log.scrollTop).toBe(0);
});

it("leaves the view alone when a modifier is pressed in a reply field", async () => {
  const { log, row } = await openingMessage();
  const field = row.appendChild(document.createElement("textarea"));
  await act(async () => {
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift", bubbles: true }));
    flushFrames();
  });
  expect(log.scrollTop).toBe(0);
});

it.each(["wheel", "touchmove", "key", "drag", "selection", "button", "link"])(
  "leaves the opening message alone after a deliberate %s",
  async (action) => {
    const { log, row } = await openingMessage();
    const target =
      action === "button" || action === "link"
        ? row.appendChild(document.createElement(action === "button" ? "button" : "a"))
        : log;
    await act(async () => {
      target.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
      if (action === "wheel" || action === "touchmove") log.dispatchEvent(new Event(action));
      if (action === "key") log.dispatchEvent(new KeyboardEvent("keydown", { key: "PageDown" }));
      if (action === "drag") log.scrollTop = 70;
      if (action === "selection") {
        row.textContent = "selected text";
        document.getSelection()!.selectAllChildren(row);
      }
      flushFrames();
    });
    expect(log.scrollTop).toBe(action === "drag" ? 70 : 0);
  },
);

it.each([false, true])(
  "follows a dock height change only after the reader returns to latest (returned=%s)",
  async (returned) => {
    const values = { ...props(), initialScrollAnchorId: undefined, showScrollButton: true };
    await act(async () => root.render(<VirtualMessageList {...values} bottomInsetPx={54} />));
    const log = host.querySelector<HTMLElement>('[role="log"]')!;
    await act(async () => {
      flushFrames();
      flushFrames();
      log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: -20 }));
      log.scrollTop = 300;
      log.dispatchEvent(new Event("scroll"));
      flushFrames();
    });
    if (returned) {
      const latest = host.querySelector<HTMLButtonElement>("[data-scroll-latest]")!;
      await act(async () => latest.click());
      // The explicit action resumes follow even before the browser reports a scroll.
      log.scrollTop = 600;
    }
    scrollToBottom.mockClear();
    await act(async () => root.render(<VirtualMessageList {...values} bottomInsetPx={78} />));
    await act(async () => {
      flushFrames();
      flushFrames();
    });
    expect(scrollToBottom).toHaveBeenCalledTimes(returned ? 1 : 0);
  },
);

it.each([true, false])(
  "follows messages that came while the list was hidden only for a reader at the latest (following=%s)",
  async (following) => {
    const values = { ...props(), initialScrollAnchorId: undefined, showScrollButton: !following };
    await act(async () => root.render(<VirtualMessageList {...values} />));
    const log = host.querySelector<HTMLElement>('[role="log"]')!;
    await act(async () => {
      flushFrames();
      flushFrames();
    });
    if (!following) {
      await act(async () => {
        log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: -20 }));
        log.scrollTop = 300;
        log.dispatchEvent(new Event("scroll"));
        flushFrames();
      });
    }
    scrollToBottom.mockClear();
    // Another view or a zoom hides the list; it comes back at the same size.
    viewportHeight = 0;
    await act(async () => resizeViewport(log));
    viewportHeight = 400;
    await act(async () => {
      resizeViewport(log);
      flushFrames();
      flushFrames();
    });
    expect(scrollToBottom).toHaveBeenCalledTimes(following ? 1 : 0);
  },
);

it.each(["follower", "reader the taller window brought to the end", "reader further up"] as const)(
  "keeps the place of a %s when a file opens beside the chat",
  async (who) => {
    const values = { ...props(), initialScrollAnchorId: undefined, showScrollButton: false };
    await act(async () => root.render(<VirtualMessageList {...values} />));
    const log = host.querySelector<HTMLElement>('[role="log"]')!;
    const settle = () => {
      flushFrames();
      flushFrames();
    };
    await act(async () => {
      settle();
      log.scrollTop = 600;
      log.dispatchEvent(new Event("scroll"));
      layOutMessages(log, 960);
      settle();
      // Pressing the file ends the scroll that opened the view.
      log.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
    });
    if (who !== "follower") {
      await act(async () => {
        log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: -20 }));
        log.scrollTop = 300;
        log.dispatchEvent(new Event("scroll"));
        settle();
      });
    }
    if (who === "reader the taller window brought to the end") {
      await act(async () => {
        viewportHeight = 700;
        resizeViewport(log);
        log.dispatchEvent(new Event("scroll"));
        settle();
      });
    }
    scrollToBottom.mockClear();
    // Every message wraps anew. A render records the new height before the width is reported.
    contentHeight = 1600;
    recordedSize.ref!.current = contentHeight;
    const toTheEnd = who !== "reader further up";
    await act(async () => {
      layOutMessages(log, 744);
      // Before this frame is painted, not a frame later.
      expect(log.scrollTop === contentHeight).toBe(toTheEnd);
      settle();
    });
    expect(scrollToBottom).toHaveBeenCalledTimes(toTheEnd ? 1 : 0);
  },
);

it("does not move a reader from a context after they have begun scrolling", async () => {
  const onContextReady = vi.fn();
  const values = {
    ...props(),
    initialScrollTargetId: "m1",
    initialScrollAnchorId: undefined,
    onContextReady,
  };
  await act(async () => root.render(<VirtualMessageList {...values} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
  const target = host.querySelector<HTMLElement>('[data-message-id="m1"]')!;
  target.getBoundingClientRect = () => ({ top: 10, bottom: 60 }) as DOMRect;
  await act(async () => log.dispatchEvent(new Event("wheel")));
  await act(async () => {
    flushFrames();
    flushFrames();
    flushFrames();
  });
  expect(onContextReady).not.toHaveBeenCalled();
});

it("only treats a reader's downward scroll as reaching a context's end", async () => {
  const onReachedContextEnd = vi.fn();
  const values = {
    ...props(),
    initialScrollTargetId: "m1",
    initialScrollAnchorId: undefined,
    onReachedContextEnd,
  };
  await act(async () => root.render(<VirtualMessageList {...values} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
  const last = host.querySelector<HTMLElement>('[data-message-id="m2"]')!;
  last.getBoundingClientRect = () =>
    ({ top: 900 - log.scrollTop, bottom: 950 - log.scrollTop }) as DOMRect;
  await act(async () => {
    flushFrames();
    flushFrames();
    flushFrames();
  });
  // A programmatic scroll must not leave the window.
  log.scrollTop = 600;
  await act(async () => log.dispatchEvent(new Event("scroll")));
  await act(async () => flushFrames());
  expect(onReachedContextEnd).not.toHaveBeenCalled();
  log.scrollTop = 400;
  await act(async () => log.dispatchEvent(new Event("scroll")));
  await act(async () => flushFrames());
  // A real scroll intent followed by moving down to the end may leave it.
  await act(async () => log.dispatchEvent(new Event("wheel")));
  log.scrollTop = 600;
  await act(async () => log.dispatchEvent(new Event("scroll")));
  expect(onReachedContextEnd).toHaveBeenCalledWith(false, true);
});

it("starts following after a live target opens at the bottom without a scroll event", async () => {
  const onScrollChange = vi.fn();
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(400);
  const values = { ...props(), liveJumpActive: true, onScrollChange };
  await act(async () => root.render(<VirtualMessageList {...values} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
  const last = host.querySelector<HTMLElement>('[data-message-id="m2"]')!;
  last.getBoundingClientRect = () => ({ top: 300, bottom: 350 }) as DOMRect;
  await act(async () => {
    flushFrames();
    flushFrames();
    flushFrames();
  });
  expect(onScrollChange).toHaveBeenCalledWith(true);
});

it("loads at most one newer page for one smooth downward scroll", async () => {
  const onReachedContextEnd = vi.fn(() => true);
  const values = {
    ...props(),
    initialScrollTargetId: "m1",
    initialScrollAnchorId: undefined,
    onReachedContextEnd,
  };
  await act(async () => root.render(<VirtualMessageList {...values} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
  const last = host.querySelector<HTMLElement>('[data-message-id="m2"]')!;
  last.getBoundingClientRect = () =>
    ({ top: 900 - log.scrollTop, bottom: 950 - log.scrollTop }) as DOMRect;
  await act(async () => {
    flushFrames();
    flushFrames();
    flushFrames();
  });
  log.scrollTop = 400;
  await act(async () => log.dispatchEvent(new Event("wheel")));
  log.scrollTop = 500;
  await act(async () => log.dispatchEvent(new Event("scroll")));
  log.scrollTop = 600;
  await act(async () => {
    log.dispatchEvent(new Event("scroll"));
    flushFrames();
    flushFrames();
  });
  expect(onReachedContextEnd).toHaveBeenCalledTimes(1);
});

it.each(["wheel", "End"])(
  "continues a context on %s at the bottom without a scroll event",
  async (gesture) => {
    const onReachedContextEnd = vi.fn(() => true);
    const values = {
      ...props(),
      initialScrollTargetId: "m1",
      initialScrollAnchorId: undefined,
      onReachedContextEnd,
    };
    await act(async () => root.render(<VirtualMessageList {...values} />));
    const log = host.querySelector<HTMLElement>('[role="log"]')!;
    log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
    const last = host.querySelector<HTMLElement>('[data-message-id="m2"]')!;
    last.getBoundingClientRect = () => ({ top: 300, bottom: 350 }) as DOMRect;
    await act(async () => {
      flushFrames();
      flushFrames();
    });
    log.scrollTop = 600;
    await act(async () => {
      if (gesture === "wheel")
        log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: 40 }));
      else log.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "End" }));
    });
    expect(onReachedContextEnd).toHaveBeenCalledWith(false, true);
  },
);

it("does not continue the context for a wheel consumed by a nested scroller", async () => {
  const onReachedContextEnd = vi.fn(() => true);
  await act(async () =>
    root.render(<VirtualMessageList {...props()} onReachedContextEnd={onReachedContextEnd} />),
  );
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  const inner = document.createElement("div");
  inner.style.overflowY = "auto";
  Object.defineProperty(inner, "scrollHeight", { value: 1000 });
  Object.defineProperty(inner, "clientHeight", { value: 200 });
  log.append(inner);
  log.scrollTop = 600;
  await act(async () =>
    inner.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: 40 })),
  );
  expect(onReachedContextEnd).not.toHaveBeenCalled();
});

it.each([false, true])(
  "only completes a delayed live handoff if the reader has not moved away (moved=%s)",
  async (movedAway) => {
    const beforeTail = vi.fn(() => false);
    const afterTail = vi.fn(() => false);
    const values = {
      ...props(),
      contextWindow: true,
      initialScrollTargetId: "m1",
      initialScrollAnchorId: undefined,
    };
    await act(async () =>
      root.render(<VirtualMessageList {...values} onReachedContextEnd={beforeTail} />),
    );
    const log = host.querySelector<HTMLElement>('[role="log"]')!;
    log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
    const last = host.querySelector<HTMLElement>('[data-message-id="m2"]')!;
    last.getBoundingClientRect = () => ({ top: 300, bottom: 350 }) as DOMRect;
    await act(async () => {
      flushFrames();
      flushFrames();
    });
    log.scrollTop = 600;
    await act(async () =>
      log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: 40 })),
    );
    expect(beforeTail).toHaveBeenCalledWith(false, true);
    if (movedAway)
      await act(async () =>
        log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: -40 })),
      );
    await act(async () =>
      root.render(<VirtualMessageList {...values} onReachedContextEnd={afterTail} />),
    );
    if (movedAway) expect(afterTail).not.toHaveBeenCalled();
    else expect(afterTail).toHaveBeenCalledWith(false, true);
  },
);

it.each(["wheel", "End", "touch"])(
  "continues a short context on %s without a scroll event",
  async (gesture) => {
    const onReachedContextEnd = vi.fn(() => true);
    vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(400);
    const values = {
      ...props(),
      contextWindow: true,
      initialScrollTargetId: "m1",
      initialScrollAnchorId: undefined,
      onReachedContextEnd,
    };
    await act(async () => root.render(<VirtualMessageList {...values} />));
    const log = host.querySelector<HTMLElement>('[role="log"]')!;
    log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
    for (const [id, top] of [
      ["m1", 100],
      ["m2", 300],
    ] as const) {
      host.querySelector<HTMLElement>(`[data-message-id="${id}"]`)!.getBoundingClientRect = () =>
        ({ top, bottom: top + 50 }) as DOMRect;
    }
    await act(async () => {
      flushFrames();
      flushFrames();
    });
    onReachedContextEnd.mockClear();
    await act(async () => {
      if (gesture === "wheel")
        log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: 40 }));
      else if (gesture === "End")
        log.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "End" }));
      else {
        for (const [type, y] of [
          ["touchstart", 200],
          ["touchmove", 150],
        ] as const) {
          const event = new Event(type, { bubbles: true });
          Object.defineProperty(event, "touches", { value: [{ clientY: y }] });
          log.dispatchEvent(event);
        }
      }
    });
    expect(onReachedContextEnd).toHaveBeenCalledWith(false, true);
  },
);

it("keeps a detached reader's place when the live list becomes virtualized", async () => {
  const messages = Array.from({ length: 79 }, (_, index) => ({
    id: `m${index}`,
    kind: "chat.message",
    by: "agent",
    data: { text: `message ${index}` },
  }));
  const values = { ...props(), messages, initialScrollAnchorId: undefined };
  await act(async () => root.render(<VirtualMessageList {...values} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
  let rowTop = 100;
  const anchor = host.querySelector<HTMLElement>('[data-message-id="m1"]')!;
  anchor.getBoundingClientRect = () =>
    ({
      top: rowTop - (log.scrollTop - 400),
      bottom: rowTop - (log.scrollTop - 400) + 50,
    }) as DOMRect;
  await act(async () => {
    flushFrames();
    flushFrames();
  });
  log.scrollTop = 400;
  await act(async () => {
    log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: -20 }));
    log.dispatchEvent(new Event("scroll"));
    flushFrames();
  });
  rowTop = 160;
  await act(async () =>
    root.render(
      <VirtualMessageList
        {...values}
        messages={[
          ...messages,
          { id: "m79", kind: "chat.message", by: "agent", data: { text: "new" } },
        ]}
      />,
    ),
  );
  await act(async () => {
    flushFrames();
    flushFrames();
  });
  expect(log.scrollTop).toBe(460);
});

it("marks a message whose whole row it shows once the view has its place, not one under the chrome or past the end", async () => {
  const highlightRef: { current: ((eventId: string) => boolean) | null } = { current: null };
  const values = {
    ...props(),
    initialScrollAnchorId: undefined,
    highlightInitialScrollAnchor: false,
    topInsetPx: 56,
    highlightVisibleMessageRef: highlightRef,
  };
  await act(async () => root.render(<VirtualMessageList {...values} />));
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.getBoundingClientRect = () => ({ top: 0, bottom: 400 }) as DOMRect;
  const place = (id: string, top: number, bottom: number) => {
    host.querySelector<HTMLElement>(`[data-message-id="${id}"]`)!.getBoundingClientRect = () =>
      ({ top, bottom }) as DOMRect;
  };
  const marked = (id: string) =>
    host.querySelector(`[data-message-id="${id}"]`)!.hasAttribute("data-highlighted");
  place("m1", 30, 90);
  place("m2", 120, 380);
  let shown = true;
  // A view still taking its opening place does not count what it shows yet, so the request
  // jumps to the message instead of marking a row the opening scroll is about to move.
  await act(async () => {
    shown = highlightRef.current!("m2");
  });
  expect(shown).toBe(false);
  expect(marked("m2")).toBe(false);
  await act(async () => flushFrames());
  await act(async () => {
    shown = highlightRef.current!("m1");
  });
  expect(shown).toBe(false);
  expect(marked("m1")).toBe(false);
  await act(async () => {
    shown = highlightRef.current!("m2");
  });
  expect(shown).toBe(true);
  expect(marked("m2")).toBe(true);
  place("m2", 120, 420);
  await act(async () => {
    shown = highlightRef.current!("m2");
  });
  expect(shown).toBe(false);
  await act(async () => root.render(<div />));
  expect(highlightRef.current).toBeNull();
});
