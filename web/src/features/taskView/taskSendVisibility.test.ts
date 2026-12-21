import { expect, it } from "vite-plus/test";
import type { LedgerEvent } from "../../types";
import { collectTaskConversation } from "./taskConversationModel";
import { sentMessageShowsInTaskView } from "./taskSendVisibility";

const message = (id: string, text: string, replyTo?: string): LedgerEvent =>
  ({
    id,
    kind: "chat.message",
    ts: "2026-11-28T00:00:00Z",
    by: "user",
    data: { text, ...(replyTo ? { reply_to: replyTo } : {}) },
  }) as LedgerEvent;

// A has no number; B names T98 and answers A, so the view shows A above B as context.
const a = message("a", "how should this look?");
const b = message("b", "T98 like this", "a");
const c = message("c", "agreed", "b");
const { memberIds } = collectTaskConversation([b], [a, b, c], "T98");

it("shows a message that names the task", () => {
  expect(sentMessageShowsInTaskView(message("new", "t98 done"), memberIds, "T98")).toBe(true);
  expect(sentMessageShowsInTaskView(message("new", "T980 done"), memberIds, "T98")).toBe(false);
});

it("shows a reply to the task's own message or to a reply under it", () => {
  expect(sentMessageShowsInTaskView(message("new", "ok", "b"), memberIds, "T98")).toBe(true);
  expect(sentMessageShowsInTaskView(message("new", "ok", "c"), memberIds, "T98")).toBe(true);
});

it("leaves out a reply to a message shown only as context above the task", () => {
  expect(sentMessageShowsInTaskView(message("new", "another idea", "a"), memberIds, "T98")).toBe(
    false,
  );
  expect(sentMessageShowsInTaskView(message("new", "hi"), memberIds, "T98")).toBe(false);
});

it("shows a reply to a later version the server traced to the task", () => {
  // The task message itself is beyond the loaded pages; the server vouches for the reply.
  const latest = message("v2", "second version attached", "task-message");
  const traced = collectTaskConversation([latest], [], "T98", new Set(["v2"])).memberIds;
  expect(sentMessageShowsInTaskView(message("new", "thanks", "v2"), traced, "T98")).toBe(true);
});
