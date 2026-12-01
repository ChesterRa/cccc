// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { searchChatMessages } from "../../services/api";
import { clearAuthToken } from "../../services/api/base";
import type { LedgerEvent } from "../../types";
import {
  forgetAttachmentListReturns,
  resetKeptAttachmentPages,
  useAttachmentMessages,
} from "./useAttachmentMessages";

vi.mock("../../services/api", () => ({ searchChatMessages: vi.fn() }));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;
let host: HTMLDivElement;
let list: ReturnType<typeof useAttachmentMessages>;
/** The rows each render showed. */
const shown: (string | undefined)[][] = [];
const file = { kind: "file", path: "state/blobs/0123_report.pdf", title: "report.pdf" };
const withFile = (id: string, by = "leader"): LedgerEvent => ({
  id,
  by,
  kind: "chat.message",
  group_id: "g",
  ts: "2026-12-01T00:00:00Z",
  data: { text: id, attachments: [file] },
});
const plain = (id: string, by = "leader"): LedgerEvent => ({
  ...withFile(id, by),
  data: { text: id, attachments: [] },
});
const page = (events: LedgerEvent[], has_more = false) => ({
  ok: true as const,
  result: { events, has_more, count: events.length },
});
const ids = () => list.events.map((event) => event.id);

function Harness(props: { group?: string; senders?: string[]; live?: LedgerEvent[] }) {
  list = useAttachmentMessages(props.group ?? "g", props.senders ?? [], props.live ?? []);
  shown.push(list.events.map((event) => event.id));
  return null;
}
async function render(props: Parameters<typeof Harness>[0] = {}) {
  await act(async () => root.render(<Harness {...props} />));
}
async function unmount() {
  await act(async () => root.unmount());
  root = createRoot(host);
}

beforeEach(() => {
  vi.resetAllMocks();
  resetKeptAttachmentPages();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("reads the newest page with the attachment filter, newest first, and pages before the oldest", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce(page([withFile("m3"), withFile("m5")], true))
    .mockResolvedValueOnce(page([withFile("m1")], false));
  await render({ senders: ["leader"] });
  expect(searchChatMessages).toHaveBeenCalledWith(
    "g",
    "",
    {
      hasAttachments: true,
      byAny: ["leader"],
      before: undefined,
      limit: 50,
      includeStatuses: false,
    },
    expect.objectContaining({ signal: expect.any(AbortSignal) }),
  );
  expect(ids()).toEqual(["m5", "m3"]);
  expect(list.hasMore).toBe(true);
  await act(async () => list.loadMore());
  expect(vi.mocked(searchChatMessages).mock.calls[1][2]).toMatchObject({ before: "m3" });
  expect(ids()).toEqual(["m5", "m3", "m1"]);
  expect(list.hasMore).toBe(false);
});

it("lists only messages with attachments, whatever a page holds", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce(page([plain("m2"), withFile("m3"), plain("m4")], true))
    .mockResolvedValueOnce(page([withFile("m1")], false));
  await render();
  expect(ids()).toEqual(["m3"]);
  await act(async () => list.loadMore());
  // The cursor moves past every message the page held.
  expect(vi.mocked(searchChatMessages).mock.calls[1][2]).toMatchObject({ before: "m2" });
  expect(ids()).toEqual(["m3", "m1"]);
});

it("adds messages with attachments that arrive after the newest page, from the right senders", async () => {
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([withFile("m1"), withFile("m3")]));
  const older = withFile("m2");
  await render({ senders: ["leader"], live: [older, withFile("m3")] });
  expect(ids()).toEqual(["m3", "m1"]);
  await render({
    senders: ["leader"],
    live: [older, withFile("m3"), plain("m4"), withFile("m5", "peer"), withFile("m6")],
  });
  // m2 is older than the newest page; m4 has no attachment; m5 is another sender's.
  expect(ids()).toEqual(["m6", "m3", "m1"]);
  expect(searchChatMessages).toHaveBeenCalledTimes(1);
});

it("reads the newest page again for an arrival when the loaded conversation is past it", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce(page([withFile("m1")]))
    .mockResolvedValueOnce(page([withFile("m1"), withFile("m6")]));
  // The newest message with attachments is older than all the conversation loaded.
  const loaded = [plain("m2"), plain("m3")];
  await render({ senders: ["leader"], live: loaded });
  expect(ids()).toEqual(["m1"]);
  // An ordinary message, or one from another sender, reads nothing.
  const quiet = [...loaded, plain("m4"), withFile("p5", "peer")];
  await render({ senders: ["leader"], live: quiet });
  expect(searchChatMessages).toHaveBeenCalledTimes(1);
  await render({ senders: ["leader"], live: [...quiet, withFile("m6")] });
  expect(searchChatMessages).toHaveBeenCalledTimes(2);
  expect(vi.mocked(searchChatMessages).mock.calls[1][2]).toMatchObject({ before: undefined });
  expect(ids()).toEqual(["m6", "m1"]);
  // Once the newest page reaches the conversation, arrivals join without a read.
  await render({ senders: ["leader"], live: [...quiet, withFile("m6"), withFile("m7")] });
  expect(searchChatMessages).toHaveBeenCalledTimes(2);
  expect(ids()).toEqual(["m7", "m6", "m1"]);
});

it("shows kept pages at once on return and adds the newest page on top", async () => {
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([withFile("m2"), withFile("m4")], true));
  await render();
  await unmount();
  let resolve!: (value: ReturnType<typeof page>) => void;
  vi.mocked(searchChatMessages).mockReturnValueOnce(new Promise((done) => (resolve = done)));
  await render();
  expect(ids()).toEqual(["m4", "m2"]);
  expect(list.loading).toBe("head");
  await act(async () => resolve(page([withFile("m4"), withFile("m6")], true)));
  expect(ids()).toEqual(["m6", "m4", "m2"]);
  // Paging continues from where the earlier visit stopped.
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([], false));
  await act(async () => list.loadMore());
  expect(vi.mocked(searchChatMessages).mock.calls[2][2]).toMatchObject({ before: "m2" });
});

it("starts again from the newest when more than a page arrived since the last visit", async () => {
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([withFile("m2"), withFile("m4")], true));
  await render();
  await unmount();
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([withFile("m8"), withFile("m9")], true));
  await render();
  expect(ids()).toEqual(["m9", "m8"]);
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([withFile("m7")], false));
  await act(async () => list.loadMore());
  expect(vi.mocked(searchChatMessages).mock.calls[2][2]).toMatchObject({ before: "m8" });
});

it("reads an older page asked for while the newest page is being read, once it is done", async () => {
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([withFile("m2"), withFile("m4")], true));
  await render();
  await unmount();
  let resolve!: (value: ReturnType<typeof page>) => void;
  vi.mocked(searchChatMessages)
    .mockReturnValueOnce(new Promise((done) => (resolve = done)))
    .mockResolvedValueOnce(page([withFile("m1")], false));
  await render();
  await act(async () => list.loadMore());
  expect(searchChatMessages).toHaveBeenCalledTimes(2);
  await act(async () => resolve(page([withFile("m4")], true)));
  expect(searchChatMessages).toHaveBeenCalledTimes(3);
  expect(vi.mocked(searchChatMessages).mock.calls[2][2]).toMatchObject({ before: "m2" });
  expect(ids()).toEqual(["m4", "m2", "m1"]);
});

it("reports which read failed and repeats it on retry", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce({ ok: false, error: { code: "daemon_down", message: "down" } })
    .mockResolvedValueOnce(page([withFile("m1")]));
  await render();
  expect(list.loaded).toBe(false);
  expect(list.error).toBe("head");
  await act(async () => list.retry());
  expect(list.error).toBeNull();
  expect(ids()).toEqual(["m1"]);
});

it("keeps one sender filter's pages apart from another's", async () => {
  vi.mocked(searchChatMessages)
    .mockResolvedValueOnce(page([withFile("m1")]))
    .mockResolvedValueOnce(page([withFile("p1", "peer")]));
  await render({ senders: ["leader"] });
  await render({ senders: ["peer"] });
  expect(ids()).toEqual(["p1"]);
  vi.mocked(searchChatMessages).mockReturnValueOnce(new Promise(() => {}));
  await render({ senders: ["leader"] });
  expect(ids()).toEqual(["m1"]);
});

it("shows nothing read before a sign-in changes, not even for one render", async () => {
  vi.mocked(searchChatMessages).mockResolvedValueOnce(page([withFile("m1")]));
  await render();
  expect(ids()).toEqual(["m1"]);
  vi.mocked(searchChatMessages).mockReturnValueOnce(new Promise(() => {}));
  shown.length = 0;
  await act(async () => clearAuthToken());
  expect(shown.length).toBeGreaterThan(0);
  expect(shown.flat()).toEqual([]);
  // The list reads again under the new sign-in.
  expect(list.loading).toBe("head");
  expect(searchChatMessages).toHaveBeenCalledTimes(2);
});

it("gives back the place left for a message once", async () => {
  vi.mocked(searchChatMessages).mockResolvedValue(page([withFile("m1")]));
  await render();
  list.leaveFor({ eventId: "m1", anchor: { id: "m1", top: -12 } });
  expect(list.takeReturn()).toEqual({ eventId: "m1", anchor: { id: "m1", top: -12 } });
  expect(list.takeReturn()).toBeNull();
});

it("drops the place once the reader leaves the view another way", async () => {
  vi.mocked(searchChatMessages).mockResolvedValue(page([withFile("m1")]));
  await render();
  list.leaveFor({ eventId: "m1", anchor: { id: "m1", top: -12 } });
  forgetAttachmentListReturns();
  expect(list.takeReturn()).toBeNull();
});
