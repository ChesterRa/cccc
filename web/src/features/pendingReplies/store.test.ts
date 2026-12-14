import { expect, it, vi } from "vite-plus/test";
import { createPendingReplyStore, hasUnsentReplyDraft, replyKey } from "./store";

it("holds automatic reloads only for actual input or a pending submission", () => {
  const store = createPendingReplyStore();
  const key = replyKey("a", "r");
  const held = () => hasUnsentReplyDraft(store.getState().entries);
  const draft = { selection: null, text: "" };
  store
    .getState()
    .setDraft(key, {
      ...draft,
      selection: { kind: "other" },
      noteOpen: true,
      text: " \u0085",
      note: "\u0085",
      files: [],
    });
  expect(held()).toBe(false);
  store.getState().setDraft(key, { ...draft, text: "\uFEFF" });
  expect(held()).toBe(true);
  store.getState().setDraft(key, { ...draft, selection: { kind: "option", id: "A" } });
  expect(held()).toBe(true);
  store.getState().setDraft(key, { ...draft, note: "remember me" });
  expect(held()).toBe(true);
  store.getState().setDraft(key, { ...draft, files: [new File(["test"], "pending.txt")] });
  expect(held()).toBe(true);
  store.getState().setDraft(key, draft);
  expect(held()).toBe(false);
  store.getState().begin(key, { v: 1, text: "sending" }, [], () => "attempt");
  expect(held()).toBe(true);
  store.getState().fail(key, "attempt", "NETWORK_ERROR", true);
  expect(held()).toBe(true);
  store.getState().complete(key, "attempt");
  expect(held()).toBe(false);
  const other = replyKey("b", "r");
  store.getState().setDraft(other, { ...draft, text: "keep while waiting" });
  expect(held()).toBe(true);
  const token = store.getState().beginClose(other)!;
  expect(held()).toBe(true);
  store.getState().completeClose(other, token);
  expect(held()).toBe(false);
});

it("keeps unsent drafts separate by Group and request", () => {
  const store = createPendingReplyStore();
  const first = replyKey("a::b", "c");
  const second = replyKey("a", "b::c");
  expect(first).not.toBe(second);
  store.getState().setDraft(first, { selection: { kind: "other" }, text: "未发送" });
  expect(store.getState().entries[first].draft.text).toBe("未发送");
  expect(store.getState().entries[second]).toBeUndefined();
  store.getState().clear(first);
  expect(store.getState().entries[first]).toBeUndefined();
});

it("retries an uncertain answer with the identical client ID and preserves the draft", () => {
  const store = createPendingReplyStore();
  const key = replyKey("group", "request");
  const newId = vi.fn(() => "first-attempt");
  const answer = { v: 1 as const, text: "  response\n" };
  store.getState().setDraft(key, { selection: { kind: "other" }, text: answer.text });
  expect(store.getState().begin(key, answer, [], newId)?.clientId).toBe("first-attempt");
  expect(store.getState().begin(key, answer, [], newId)).toBeNull();
  store.getState().fail(key, "first-attempt", "NETWORK_ERROR", true);
  store.getState().setDraft(key, { selection: { kind: "other" }, text: "different" });
  store.getState().clear(key);
  expect(store.getState().entries[key].draft.text).toBe(answer.text);
  expect(store.getState().begin(key, { v: 1, text: "different" }, [], newId)).toBeNull();
  expect(store.getState().begin(key, answer, [], newId)?.clientId).toBe("first-attempt");
  expect(newId).toHaveBeenCalledOnce();
  store.getState().complete(key, "some-other-id");
  expect(store.getState().entries[key]).toBeDefined();
  store.getState().complete(key, "first-attempt");
  expect(store.getState().entries[key]).toMatchObject({ closed: "answered", attempt: null });
  expect(store.getState().begin(key, answer, [], newId)).toBeNull();
});

it("allows editing after a definite rejection", () => {
  const store = createPendingReplyStore();
  const key = replyKey("g", "e");
  store.getState().setDraft(key, { selection: { kind: "option", id: "A" }, text: "" });
  store.getState().begin(key, { v: 1, option_id: "A" }, [], () => "id");
  store.getState().fail(key, "id", "invalid_answer", false);
  store.getState().setDraft(key, { selection: { kind: "option", id: "B" }, text: "" });
  expect(store.getState().entries[key].draft.selection).toEqual({ kind: "option", id: "B" });
  expect(store.getState().entries[key].attempt).toBeNull();
});

it("retries only with the very files the uncertain attempt sent", () => {
  const store = createPendingReplyStore();
  const key = replyKey("g", "e");
  const file = new File(["plan"], "plan.txt");
  const answer = { v: 1 as const, option_id: "A" };
  expect(store.getState().begin(key, answer, [file], () => "id")?.files).toEqual([file]);
  store.getState().fail(key, "id", "uncertain", true);
  expect(store.getState().begin(key, answer, [], () => "other")).toBeNull();
  // The same name and bytes in another file object is not the upload that may have landed.
  expect(
    store.getState().begin(key, answer, [new File(["plan"], "plan.txt")], () => "other"),
  ).toBeNull();
  expect(store.getState().begin(key, answer, [file, file], () => "other")).toBeNull();
  const retry = store.getState().begin(key, answer, [file], () => "other");
  expect(retry?.clientId).toBe("id");
  expect(retry?.files[0]).toBe(file);
});
