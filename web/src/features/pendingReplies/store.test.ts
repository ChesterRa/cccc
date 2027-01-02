import { expect, it, vi } from "vite-plus/test";
import {
  createPendingReplyStore,
  hasUnsentReplyDraft,
  hasUnsentStepDraft,
  replyKey,
  stepKey,
} from "./store";

const PEER = { id: "peer", name: "Writer" };
const LEAD = { id: "lead", name: "Lead" };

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

it("holds a step's reply while it has words or files or a send is not confirmed", () => {
  const store = createPendingReplyStore();
  const key = stepKey("g1", "T5");
  const held = () => hasUnsentStepDraft(store.getState().steps);
  store.getState().setStepDraft(key, { text: " \u0085", files: [] });
  expect(held()).toBe(false);
  store.getState().setStepDraft(key, { text: "\uFEFF", to: "peer" });
  expect(held()).toBe(true);
  store.getState().setStepDraft(key, { text: "", files: [new File(["x"], "x.txt")], to: "peer" });
  expect(held()).toBe(true);

  // Sent and not confirmed: what it carried stays, and the draft cannot change under it.
  store.getState().setStepDraft(key, { text: "done", to: "peer" });
  const first = store.getState().beginStep(key, PEER, () => "c1")!;
  expect(first).toMatchObject({ clientId: "c1", text: "done", to: PEER, phase: "sending" });
  expect(store.getState().beginStep(key, PEER, () => "c2")).toBeNull();
  store.getState().failStep(key, "c1", "unknown", true);
  store.getState().setStepDraft(key, { text: "changed", to: "lead" });
  expect(store.getState().steps[key].draft.text).toBe("done");
  const again = store.getState().beginStep(key, LEAD, () => "c3")!;
  expect(again).toMatchObject({ clientId: "c1", text: "done", to: PEER });
  store.getState().completeStep(key, "c1");
  expect(store.getState().steps[key]).toBeUndefined();
  expect(held()).toBe(false);

  // A refusal frees the draft to change; the next send is a new one.
  store.getState().setStepDraft(key, { text: "retry", to: "peer" });
  store.getState().beginStep(key, PEER, () => "c4");
  store.getState().failStep(key, "c4", "refused", false);
  expect(store.getState().steps[key]).toMatchObject({ attempt: null, error: "refused" });
  expect(store.getState().beginStep(key, PEER, () => "c5")?.clientId).toBe("c5");
});

it("drops step drafts a fresh list no longer holds, but not a send on its way or another Group's", () => {
  const store = createPendingReplyStore();
  const kept = stepKey("g1", "T1");
  const gone = stepKey("g1", "T2");
  const sending = stepKey("g1", "T3");
  const elsewhere = stepKey("g2", "T9");
  for (const key of [kept, gone, sending, elsewhere])
    store.getState().setStepDraft(key, { text: "draft", to: "peer" });
  store.getState().beginStep(sending, PEER, () => "c1");
  store.getState().retainSteps(["g1"], [kept]);
  expect(Object.keys(store.getState().steps).sort()).toEqual([elsewhere, kept, sending].sort());
  store.getState().retainGroups(["g1"]);
  expect(Object.keys(store.getState().steps).sort()).toEqual([kept, sending].sort());
  store.getState().clearAll();
  expect(store.getState().steps).toEqual({});
});
