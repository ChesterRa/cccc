// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { resetKeptAttachmentPages } from "../../hooks/chat/useAttachmentMessages";
import { searchChatMessages } from "../../services/api";
import type { Actor, LedgerEvent } from "../../types";
import { ChatAttachmentList } from "./ChatAttachmentList";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api")>()),
  searchChatMessages: vi.fn(),
}));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;
let host: HTMLDivElement;
const actors = [{ id: "leader", title: "Lead" }] as Actor[];
const image = {
  kind: "image",
  path: "state/blobs/aa_chart.png",
  title: "chart.png",
  mime_type: "image/png",
};
const pdf = {
  kind: "file",
  path: "state/blobs/bb_report.pdf",
  title: "report.pdf",
  mime_type: "application/pdf",
};
const archive = { kind: "file", path: "state/blobs/cc_logs.zip", title: "logs.zip" };
const message = (id: string, data: Record<string, unknown>, by = "leader"): LedgerEvent => ({
  id,
  by,
  kind: "chat.message",
  group_id: "g",
  ts: "2026-12-01T03:04:05Z",
  data: { to: ["user"], ...data },
});
const page = (events: LedgerEvent[], has_more = false) => ({
  ok: true as const,
  result: { events, has_more, count: events.length },
});
const onShow = vi.fn();

async function render(
  props: {
    senders?: string[];
    readOnly?: boolean;
    bottomInsetPx?: number;
    loadedEvents?: LedgerEvent[];
  } = {},
) {
  await act(async () =>
    root.render(
      <ChatAttachmentList
        groupId="g"
        senders={props.senders ?? []}
        loadedEvents={props.loadedEvents ?? []}
        actors={actors}
        groupLabelById={{ g: "Here", g2: "Release" }}
        isDark={false}
        readOnly={props.readOnly ?? false}
        bottomInsetPx={props.bottomInsetPx ?? 0}
        onShowInConversation={onShow}
      />,
    ),
  );
}
const rows = () => [...host.querySelectorAll<HTMLElement>("[data-attachment-row]")];
const listNode = () => host.querySelector<HTMLElement>("[data-attachment-list]")!;
const leaveFrom = (index: number) =>
  act(async () => rows()[index].querySelector<HTMLButtonElement>("[data-show-in-chat]")!.click());
async function remount() {
  await act(async () => root.unmount());
  root = createRoot(host);
}
/** Lays the rows out 100px tall, one under another, while `run` runs. */
async function withRows(run: () => Promise<void>) {
  const saved = ["offsetTop", "offsetHeight"].map(
    (name) => [name, Object.getOwnPropertyDescriptor(HTMLElement.prototype, name)] as const,
  );
  const rowIndex = (node: HTMLElement) =>
    node.hasAttribute("data-attachment-row") && node.parentElement
      ? [...node.parentElement.children].indexOf(node)
      : -1;
  Object.defineProperty(HTMLElement.prototype, "offsetTop", {
    configurable: true,
    get(this: HTMLElement) {
      return Math.max(0, rowIndex(this)) * 100;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
    configurable: true,
    get(this: HTMLElement) {
      return rowIndex(this) >= 0 ? 100 : 0;
    },
  });
  try {
    await run();
  } finally {
    for (const [name, descriptor] of saved) {
      if (descriptor) Object.defineProperty(HTMLElement.prototype, name, descriptor);
      else delete (HTMLElement.prototype as unknown as Record<string, unknown>)[name];
    }
  }
}

beforeEach(() => {
  vi.mocked(searchChatMessages).mockReset();
  onShow.mockReset();
  resetKeptAttachmentPages();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("lists each message with its sender, recipients, text and attachments, newest first", async () => {
  vi.mocked(searchChatMessages).mockResolvedValueOnce(
    page([
      message("m1", { text: "first\n\n  report", attachments: [pdf, archive] }),
      message("m2", { text: "two charts", attachments: [image, { ...image, title: "b.png" }] }),
      message(
        "m3",
        { text: "[image]", source_platform: "wecom", attachments: [image], to: [] },
        "user",
      ),
    ]),
  );
  await render();
  expect(rows().map((row) => row.dataset.attachmentRow)).toEqual(["m3", "m2", "m1"]);
  const [wecom, charts, report] = rows();
  expect(report.textContent).toContain("Lead");
  expect(report.textContent).toContain("→ messageAuthorYou");
  expect(report.textContent).toContain("first report");
  expect(report.querySelectorAll("[data-image-frame]")).toHaveLength(0);
  expect(report.textContent).toContain("report.pdf");
  expect(report.textContent).toContain("logs.zip");
  expect(charts.querySelectorAll("[data-image-frame]")).toHaveLength(2);
  // An IM's stand-in text for a picture is left out; the thumbnail says it.
  expect(wecom.textContent).toContain("messageAuthorYou");
  expect(wecom.textContent).not.toContain("[image]");
  expect(wecom.querySelectorAll("[data-image-frame]")).toHaveLength(1);
});

it("names a sender as the chat does, for a copy from another Group and a member's title", async () => {
  vi.mocked(searchChatMessages).mockResolvedValueOnce(
    page([
      message("m1", { text: "renamed", sender_title: "Old lead", attachments: [pdf] }),
      { ...message("m2", { text: "copied", attachments: [pdf], src_group_id: "g2" }, "g2::user") },
    ]),
  );
  await render();
  const [copy, renamed] = rows();
  expect(copy.textContent).toContain("Release::user");
  expect(copy.textContent).not.toContain("g2::");
  // The title stored with the message, as its head in the chat shows it.
  expect(renamed.textContent).toContain("Old lead");
});

it("opens a message in the chat and comes back to the same place with focus on its key", async () => {
  vi.mocked(searchChatMessages).mockResolvedValue(
    page([message("m1", { text: "a", attachments: [pdf] }), message("m2", { attachments: [pdf] })]),
  );
  await withRows(async () => {
    await render();
    listNode().scrollTop = 180;
    const key = rows()[1].querySelector<HTMLButtonElement>("[data-show-in-chat]")!;
    expect(key.textContent).toBe("showInConversation");
    await leaveFrom(1);
    expect(onShow).toHaveBeenCalledWith("m1");
    await remount();
    await render();
    expect(listNode().scrollTop).toBe(180);
    expect(document.activeElement).toBe(
      rows()[1].querySelector<HTMLButtonElement>("[data-show-in-chat]"),
    );
    // Opened again from its tab, the list starts at the newest.
    await remount();
    await render();
    expect(listNode().scrollTop).toBe(0);
  });
});

it("reaches the place it gives back once the member dock over its bottom is measured", async () => {
  vi.mocked(searchChatMessages).mockResolvedValue(
    page([message("m1", { text: "a", attachments: [pdf] }), message("m2", { attachments: [pdf] })]),
  );
  // The list scrolls only as far as its bottom padding lets it: 31px without the dock's
  // inset, 85px with it.
  let top = 0;
  Object.defineProperty(HTMLElement.prototype, "scrollTop", {
    configurable: true,
    get() {
      return top;
    },
    set(this: HTMLElement, value: number) {
      top = Math.max(0, Math.min(value, parseFloat(this.style.paddingBottom) > 8 ? 85 : 31));
    },
  });
  try {
    await withRows(async () => {
      await render({ bottomInsetPx: 54 });
      listNode().scrollTop = 85;
      await leaveFrom(1);
      await remount();
      // Back from the chat, the dock is measured after the list comes back.
      await render({ bottomInsetPx: 0 });
      expect(top).toBe(31);
      // Setting the place scrolls the list, and the browser reports that as it does the
      // reader's own scrolling.
      await act(async () => listNode().dispatchEvent(new Event("scroll")));
      await render({ bottomInsetPx: 54 });
      expect(top).toBe(85);
      // The reader scrolling elsewhere first keeps their own place.
      await leaveFrom(1);
      await remount();
      await render({ bottomInsetPx: 0 });
      expect(top).toBe(31);
      listNode().scrollTop = 20;
      await act(async () => listNode().dispatchEvent(new Event("scroll")));
      await render({ bottomInsetPx: 54 });
      expect(top).toBe(20);
    });
  } finally {
    delete (HTMLElement.prototype as { scrollTop?: number }).scrollTop;
  }
});

it("comes back to the row that was in view when attachments arrived meanwhile", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce(
      page([
        message("m1", { attachments: [pdf] }),
        message("m2", { attachments: [pdf] }),
        message("m3", { attachments: [pdf] }),
      ]),
    )
    .mockReturnValue(new Promise(() => {}));
  await withRows(async () => {
    await render({ loadedEvents: [message("m3", { attachments: [pdf] })] });
    expect(rows().map((row) => row.dataset.attachmentRow)).toEqual(["m3", "m2", "m1"]);
    // Half of m2 is above the top of the view.
    listNode().scrollTop = 150;
    await leaveFrom(2);
    await remount();
    // A message with an attachment arrived while the chat was open.
    await render({
      loadedEvents: [message("m3", { attachments: [pdf] }), message("m4", { attachments: [pdf] })],
    });
    expect(rows().map((row) => row.dataset.attachmentRow)).toEqual(["m4", "m3", "m2", "m1"]);
    expect(listNode().scrollTop).toBe(250);
    expect(document.activeElement).toBe(rows()[3].querySelector("[data-show-in-chat]"));
  });
});

it("keeps the rows in view where they were when attachments join after it comes back, from the top too", async () => {
  const three = ["m1", "m2", "m3"].map((id) => message(id, { attachments: [pdf] }));
  const m4 = message("m4", { attachments: [pdf] });
  let resolve!: (value: ReturnType<typeof page>) => void;
  const readAgainLater = () =>
    vi.mocked(searchChatMessages).mockReturnValueOnce(new Promise((done) => (resolve = done)));
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page(three));
  await withRows(async () => {
    // The loaded conversation does not reach the newest attachment, so one that arrived joins
    // once the newest page is read again on the way back.
    await render();
    expect(listNode().scrollTop).toBe(0);
    await leaveFrom(1);
    await remount();
    readAgainLater();
    await render();
    expect(listNode().scrollTop).toBe(0);
    await act(async () => resolve(page([...three, m4])));
    expect(rows().map((row) => row.dataset.attachmentRow)).toEqual(["m4", "m3", "m2", "m1"]);
    // m3 was first in view at the top and still is, with m4 above it.
    expect(listNode().scrollTop).toBe(100);
    expect(document.activeElement).toBe(rows()[2].querySelector("[data-show-in-chat]"));
    // From the middle: half of m3 above the view.
    listNode().scrollTop = 150;
    await leaveFrom(2);
    await remount();
    readAgainLater();
    await render();
    expect(listNode().scrollTop).toBe(150);
    await act(async () => resolve(page([...three, m4, message("m5", { attachments: [pdf] })])));
    expect(listNode().scrollTop).toBe(250);
    expect(document.activeElement).toBe(rows()[3].querySelector("[data-show-in-chat]"));
  });
});

it("shows attachments that arrive while the reader stays at the top", async () => {
  vi.mocked(searchChatMessages).mockResolvedValue(
    page([message("m1", { attachments: [pdf] }), message("m2", { attachments: [pdf] })]),
  );
  await withRows(async () => {
    await render({ loadedEvents: [message("m2", { attachments: [pdf] })] });
    // Opened again from its tab, the kept rows show at once.
    await remount();
    await render({ loadedEvents: [message("m2", { attachments: [pdf] })] });
    await render({
      loadedEvents: [message("m2", { attachments: [pdf] }), message("m3", { attachments: [pdf] })],
    });
    expect(rows()[0].dataset.attachmentRow).toBe("m3");
    expect(listNode().scrollTop).toBe(0);
  });
});

it("starts at the newest when the sender filter changes", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce(page([message("m1", { attachments: [pdf] })]))
    .mockResolvedValueOnce(
      page([message("m1", { attachments: [pdf] }), message("p1", { attachments: [pdf] }, "peer")]),
    )
    .mockReturnValue(new Promise(() => {}));
  await render({ senders: ["leader"] });
  await render({ senders: [] });
  listNode().scrollTop = 150;
  // Back to a filter read before: its kept rows show at once, from the newest.
  await render({ senders: ["leader"] });
  expect(rows().map((row) => row.dataset.attachmentRow)).toEqual(["m1"]);
  expect(listNode().scrollTop).toBe(0);
});

it("says when the Group has no attachments, and gives the general text under a sender filter", async () => {
  vi.mocked(searchChatMessages).mockResolvedValue(page([]));
  await render();
  expect(host.textContent).toContain("attachmentsView.empty");
  await render({ senders: ["leader"] });
  expect(host.textContent).toContain("noResults");
  expect(host.textContent).not.toContain("attachmentsView.empty");
});

it("offers a retry when the list cannot be read", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce({ ok: false, error: { code: "daemon_down", message: "down" } })
    .mockResolvedValueOnce(page([message("m1", { text: "ok", attachments: [pdf] })]));
  await render();
  expect(host.textContent).toContain("attachmentsView.loadFailed");
  const retry = [...host.querySelectorAll("button")].find(
    (button) => button.textContent === "common:retry",
  )!;
  await act(async () => retry.click());
  expect(rows()).toHaveLength(1);
  expect(host.textContent).not.toContain("attachmentsView.loadFailed");
});

it("has no way into the chat in a read-only view", async () => {
  vi.mocked(searchChatMessages).mockResolvedValue(
    page([message("m1", { text: "a", attachments: [pdf] })]),
  );
  await render({ readOnly: true });
  expect(rows()).toHaveLength(1);
  expect(host.querySelector("[data-show-in-chat]")).toBeNull();
});
