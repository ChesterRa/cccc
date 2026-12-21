import { describe, expect, it } from "vite-plus/test";
import fixture from "../../../../tests/fixtures/task_conversation_membership.json";
import { shouldShowInConversation } from "../../hooks/chat/chatTabBasics";
import type { LedgerEvent } from "../../types";
import { isFormalChatMessageEvent } from "../../utils/chatSend";
import { isInboundCopy } from "../../utils/inboundCopy";
import {
  belongsToTask,
  collectTaskConversation,
  mentionsTask,
  replyTarget,
} from "./taskConversationModel";

let clock = 0;
function message(id: string, text: string, extra: Record<string, unknown> = {}): LedgerEvent {
  clock += 1;
  return {
    id,
    kind: "chat.message",
    group_id: "g1",
    by: "worker",
    ts: `2026-11-27T00:00:${String(clock).padStart(2, "0")}Z`,
    data: { text, ...extra },
  };
}
const ref = (taskId: string) => ({ refs: [{ kind: "task_ref", task_id: taskId }] });
const ids = (events: LedgerEvent[]) => events.map((event) => event.id);

describe("which messages name a task", () => {
  it.each(fixture.cases)("matches the ledger search contract for $id", (row) => {
    const event = { ...message(row.id, row.data.text, row.data), kind: row.kind ?? "chat.message" };
    event.by = row.by ?? event.by;
    expect(isInboundCopy(event)).toBe(row.inbound);
    expect(belongsToTask(event, fixture.task_id)).toBe(row.matches);
  });

  it.each([
    ["T98 is done", true],
    ["已完成T98。", true],
    ["see (t98)", true],
    ["T981 is done", false],
    ["T9810", false],
    ["XT98", false],
    ["commit a1T98ff0", false],
    ["T98_draft", false],
    ["nothing here", false],
  ])("%s -> %s", (text, expected) => {
    expect(mentionsTask(message("m", text), "T98")).toBe(expected);
  });
});

describe("a task's conversation", () => {
  it("joins search results with loaded messages and follows reply chains both ways", () => {
    const question = message("q", "how should we do this?");
    const tagged = message("a", "tracking it", { ...ref("T98"), reply_to: "q" });
    const reply = message("r", "sounds good", { reply_to: "a" });
    const replyToReply = message("rr", "agreed", { reply_to: "r" });
    const unrelated = message("u", "lunch?");
    const old = message("old", "T98 kickoff");
    const view = collectTaskConversation(
      [old, tagged],
      [question, tagged, reply, replyToReply, unrelated],
      "T98",
    );
    expect(ids(view.events).sort()).toEqual(["a", "old", "q", "r", "rr"]);
    expect(view.contextIncomplete).toBe(false);
  });

  it("leaves out other members' replies to the same question", () => {
    const question = message("q", "status, everyone?");
    const mine = message("mine", "T98 is green", { reply_to: "q" });
    const theirs = message("theirs", "billing is blocked", { reply_to: "q" });
    const underTheirs = message("deep", "since Monday", { reply_to: "theirs" });
    const underMine = message("ack", "thanks", { reply_to: "mine" });
    const view = collectTaskConversation(
      [],
      [question, mine, theirs, underTheirs, underMine],
      "T98",
    );
    expect(ids(view.events).sort()).toEqual(["ack", "mine", "q"]);
  });

  it("keeps a connected reply as context without treating foreign task IDs as seeds", () => {
    const local = message("local", "T98 update", { dst_instance_id: "remote" });
    const reply = message("reply", "got it", { src_instance_id: "remote", reply_to: "local" });
    const unrelated = message("unrelated", "T98 in another group", { src_group_id: "remote" });
    const view = collectTaskConversation([unrelated], [local, reply, unrelated], "T98");
    expect(ids(view.events)).toEqual(["local", "reply"]);
  });

  it("follows what a task message answers up through every level", () => {
    const root = message("root", "plan?");
    const middle = message("mid", "three steps", { reply_to: "root" });
    const seed = message("seed", "T98 covers step one", { reply_to: "mid" });
    const view = collectTaskConversation([], [root, middle, seed], "T98");
    expect(ids(view.events)).toEqual(["root", "mid", "seed"]);
  });

  it("follows all descendants through a reply also included as a task message's ancestor", () => {
    const root = message("root", "T98 kickoff");
    const middle = message("mid", "details", { reply_to: "root" });
    const seed = message("seed", "T98 update", { reply_to: "mid" });
    const reply = message("reply", "confirmed", { reply_to: "mid" });
    const view = collectTaskConversation([], [root, middle, seed, reply], "T98");
    expect(ids(view.events)).toEqual(["root", "mid", "seed", "reply"]);
  });

  it("orders by time and shows each message once", () => {
    const first = message("1", "T98 one");
    const second = message("2", "T98 two");
    const view = collectTaskConversation([second, first], [first, second], "T98");
    expect(ids(view.events)).toEqual(["1", "2"]);
  });

  it("drops server hits that only contain the ID inside a longer one", () => {
    const view = collectTaskConversation([message("x", "T981 only")], [], "T98");
    expect(view.events).toEqual([]);
  });

  it("says so when a shown message replies to one that is not at hand", () => {
    const orphan = message("a", "T98 follow-up", { reply_to: "gone" });
    const view = collectTaskConversation([orphan], [], "T98");
    expect(ids(view.events)).toEqual(["a"]);
    expect(view.contextIncomplete).toBe(true);
  });

  it("includes a message still being sent, which has no ledger ID yet", () => {
    const pending = { ...message("", "T98 on it"), id: undefined } as unknown as LedgerEvent;
    expect(collectTaskConversation([], [pending], "T98").events).toHaveLength(1);
  });

  it("keeps a reply the server traced to the task when the task message is not at hand", () => {
    const latest = message("v2", "second version attached", { reply_to: "delegation" });
    const view = collectTaskConversation([latest], [], "T98", new Set(["v2"]));
    expect(ids(view.events)).toEqual(["v2"]);
    expect([...view.memberIds]).toEqual(["v2"]);
    expect(view.contextIncomplete).toBe(true);
  });

  it("leaves out a reply the server did not vouch for", () => {
    const stray = message("stray", "second version attached", { reply_to: "elsewhere" });
    expect(collectTaskConversation([stray], [], "T98").events).toEqual([]);
  });

  it("counts the task's messages and the replies under them as members, not their context", () => {
    const question = message("q", "how should we do this?");
    const tagged = message("a", "T98 like this", { reply_to: "q" });
    const reply = message("r", "agreed", { reply_to: "a" });
    const view = collectTaskConversation([], [question, tagged, reply], "T98");
    expect(ids(view.events)).toEqual(["q", "a", "r"]);
    expect([...view.memberIds].sort()).toEqual(["a", "r"]);
  });
});

// The daemon walks replies only through messages a reader can see; the rows say which those are.
describe("which replies join a task's conversation", () => {
  const rows = fixture.reply_cases.map((row) => ({
    row,
    event: { ...message(row.id, row.data.text, row.data), kind: row.kind ?? "chat.message" },
  }));
  const visible = (event: LedgerEvent) =>
    isFormalChatMessageEvent(event) && shouldShowInConversation(event);

  it.each(rows)("shows $row.id in the conversation: $row.visible", ({ row, event }) => {
    expect(visible(event)).toBe(row.visible);
  });

  it("keeps every reply the daemon traces and agrees with it on the rest", () => {
    const traced = rows.filter(({ row }) => row.member).map(({ event }) => event);
    const vouched = new Set(traced.filter((event) => replyTarget(event)).map((event) => event.id!));
    const shown = rows.map(({ event }) => event).filter(visible);
    for (const loaded of [[], shown]) {
      const view = collectTaskConversation(traced, loaded, fixture.task_id, vouched);
      expect([...view.memberIds].sort()).toEqual(ids(traced).sort());
    }
  });
});
