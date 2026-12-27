// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { LedgerEvent } from "../types";
import { MessageReplyQuote } from "./messageBubble/MessageReplyQuote";
import { VirtualMessageList } from "./VirtualMessageList";
import type { VirtualMessageListProps } from "./virtualMessageList/types";

// Keep the real virtualizer and record which messages it mounts before the
// first scheduled scroll. Checking only the eventual position misses a second render.
const mounted = vi.hoisted(() => [] as string[]);
vi.mock("./MessageBubble", () => ({
  MessageBubble: ({
    event,
    resolvedReplyQuoteText,
    onOpenReplyTarget,
    onViewContext,
  }: {
    event: LedgerEvent;
    resolvedReplyQuoteText: string;
    onOpenReplyTarget: (id: string) => void;
    onViewContext?: (id: string) => void;
  }) => {
    mounted.push(String(event.id));
    const target = event.data && "reply_to" in event.data ? String(event.data.reply_to) : "";
    return resolvedReplyQuoteText ? (
      <div data-context-menu={!!onViewContext}>
        <MessageReplyQuote
          text={resolvedReplyQuoteText}
          replyToEventId={target}
          onOpenReplyTarget={onOpenReplyTarget}
        />
      </div>
    ) : null;
  },
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

let host: HTMLDivElement;
let root: Root;
const messages: LedgerEvent[] = Array.from({ length: 120 }, (_, i) => ({
  id: "m" + i,
  kind: "chat.message",
  by: "agent",
  data: { text: "a line\n".repeat(1 + (i % 5)) },
}));

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(window, "requestAnimationFrame").mockReturnValue(1);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(390);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(100);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function openList(options: Partial<VirtualMessageListProps> = {}) {
  mounted.length = 0;
  await act(async () => {
    root.render(
      <VirtualMessageList
        messages={messages}
        actors={[]}
        agentStates={[]}
        taskById={new Map()}
        isDark={false}
        groupId="group"
        groupLabelById={{}}
        onReply={vi.fn()}
        onShowRecipients={vi.fn()}
        showScrollButton={false}
        onScrollButtonClick={vi.fn()}
        chatUnreadCount={0}
        {...options}
      />,
    );
  });
}

const reply = {
  id: "reply",
  kind: "chat.message",
  by: "agent",
  data: { text: "Which price?", reply_to: "original", quote_text: "Our new price…" },
};
const quoteButton = () => host.querySelector<HTMLButtonElement>("button[data-message-quote]")!;

it.each([false, true])(
  "opens a missing quote without changing the row actions (filtered: %s)",
  async (filtered) => {
    const cancel = vi.fn();
    const open = vi.fn(() => cancel);
    await openList({ messages: [reply], hasActiveFilters: filtered, onViewContext: open });
    expect(quoteButton().closest("[data-context-menu]")?.getAttribute("data-context-menu")).toBe(
      String(filtered),
    );
    act(() => quoteButton().click());
    expect(open).toHaveBeenCalledWith("original");
    expect(host.textContent).not.toContain("replyTargetNotLoaded");
    await openList({ viewKey: "other-group" });
    expect(cancel).toHaveBeenCalledOnce();
  },
);

it("cancels the pending quote read when the reader returns to the latest message", async () => {
  const cancel = vi.fn();
  await openList({
    messages: [reply],
    onViewContext: () => cancel,
    showScrollButton: true,
    chatUnreadCount: 1,
  });
  act(() => quoteButton().click());
  act(() => host.querySelector<HTMLButtonElement>("[data-scroll-latest]")!.click());
  expect(cancel).toHaveBeenCalledOnce();
});

it("does not replace an open context window with a nested quote", async () => {
  const open = vi.fn();
  await openList({ messages: [reply], contextWindow: true, onViewContext: open });
  act(() => quoteButton().click());
  expect(open).not.toHaveBeenCalled();
  expect(host.textContent).toContain("replyTargetNotLoaded");
});

it.each(["ready", "loading"])(
  "mounts the newest messages first when the live tail is %s on entry",
  async (state) => {
    if (state === "loading") await openList({ messages: [] });
    await openList();
    expect(mounted).toContain("m119");
    expect(mounted).not.toContain("m0");
  },
);

it("keeps the requested message in the first live range after leaving its context", async () => {
  await openList({
    viewKey: "group:window:m43",
    messages: messages.slice(13, 74),
    contextWindow: true,
    initialScrollTargetId: "m43",
  });
  await openList({
    viewKey: "group:live:jump:1",
    liveJumpActive: true,
    initialScrollAnchorId: "m43",
    initialScrollAnchorOffsetPx: -101,
    showScrollButton: true,
    chatUnreadCount: 2,
  });
  expect(mounted).toContain("m43");
  expect(mounted).not.toContain("m0");
  expect(mounted).not.toContain("m119");
});

it("starts a jump within a filtered live list at the requested message", async () => {
  await openList({ liveJumpActive: true, initialScrollAnchorId: "m72", hasActiveFilters: true });
  expect(mounted).toContain("m72");
  expect(mounted).not.toContain("m0");
});

it("keeps a jump to the last message within the live range", async () => {
  await openList({ liveJumpActive: true, initialScrollAnchorId: "m119" });
  expect(mounted).toContain("m119");
  expect(mounted).not.toContain("m0");
});

it.each([
  { initialScrollOffsetPx: 0 },
  { liveJumpActive: true, initialScrollAnchorId: "m43", initialScrollOffsetPx: 0 },
  { liveJumpActive: true, initialScrollAnchorId: "missing" },
  { initialScrollTargetId: "m4" },
  { initialScrollAnchorId: "m43" },
  { contextWindow: true },
  { hasActiveFilters: true },
  { chatUnreadCount: 1 },
  { showScrollButton: true },
])("keeps the existing opening position for %o", async (props) => {
  await openList(props);
  expect(mounted).toContain("m0");
  expect(mounted).not.toContain("m119");
});

it("places a list drawn whole at its end before the first scheduled scroll", async () => {
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(3000);
  const scroller = () => host.querySelector<HTMLElement>(".chat-reading-scroller")!;
  await openList({ messages: messages.slice(0, 30) });
  expect(scroller().scrollTop).toBe(3000);
  // Once it has opened, later messages and pictures leave the reader where they are.
  scroller().scrollTop = 500;
  await openList({ messages: messages.slice(0, 31) });
  expect(scroller().scrollTop).toBe(500);
});

it("counts only the reader as leaving the newest message while the list takes its place", async () => {
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(3000);
  const frames: FrameRequestCallback[] = [];
  vi.mocked(window.requestAnimationFrame).mockImplementation((run) => frames.push(run));
  const onScrollChange = vi.fn();
  await openList({ messages: messages.slice(0, 30), onScrollChange });
  const scroller = host.querySelector<HTMLElement>(".chat-reading-scroller")!;
  const scrollTo = (top: number) =>
    act(async () => {
      scroller.scrollTop = top;
      scroller.dispatchEvent(new Event("scroll"));
    });
  // Rows and the composer still change height: first before the scheduled scroll, then on its way.
  await scrollTo(2400);
  expect(onScrollChange).not.toHaveBeenCalled();
  await act(async () => frames.splice(0).forEach((run) => run(0)));
  await scrollTo(2300);
  expect(onScrollChange).not.toHaveBeenCalled();
  await act(async () => {
    scroller.dispatchEvent(new WheelEvent("wheel", { deltaY: -200, bubbles: true }));
  });
  await scrollTo(2000);
  expect(onScrollChange).toHaveBeenLastCalledWith(false);
});

it.each([
  { initialScrollOffsetPx: 40 },
  { initialScrollTargetId: "m4" },
  { initialScrollAnchorId: "m4" },
  { contextWindow: true },
])("leaves a list drawn whole to its opening place for %o", async (props) => {
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(3000);
  await openList({ messages: messages.slice(0, 30), ...props });
  expect(host.querySelector<HTMLElement>(".chat-reading-scroller")!.scrollTop).not.toBe(3000);
});

it("does not jump to the end when an open list becomes virtual", async () => {
  await openList({ messages: messages.slice(0, 79) });
  await openList();
  expect(mounted).toContain("m0");
  expect(mounted).not.toContain("m119");
});

it("starts inside the conversation at a saved offset", async () => {
  await openList({ initialScrollAnchorId: "m42", initialScrollOffsetPx: 6000 });
  expect(mounted.length).toBeGreaterThan(0);
  expect(mounted).not.toContain("m0");
  expect(mounted).not.toContain("m119");
});

it("respects a scroll gesture before the first messages arrive", async () => {
  await openList({ messages: [] });
  const log = host.querySelector(".chat-reading-scroller")!;
  await act(async () => {
    log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: -100 }));
  });
  await openList();
  expect(mounted).toContain("m0");
  expect(mounted).not.toContain("m119");
});
