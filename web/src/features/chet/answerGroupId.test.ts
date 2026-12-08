import { expect, it } from "vite-plus/test";
import type { ChetGroupSource } from "../../services/api/chet";
import { answerGroupId, type ChetRequestItem } from "./chetTimeline";

const available: ChetGroupSource = {
  status: "available",
  group_title: "Group",
  sender_title: "Member",
  text: "how do I release?",
  sent_at: "2026-12-08T12:00:00Z",
  has_attachments: false,
  truncated: false,
  reply_event_id: null,
};

function request(
  id: string,
  turn: string,
  from: { group?: string; source?: ChetGroupSource; context?: string } = {},
): ChetRequestItem {
  return {
    kind: "request",
    id,
    source: from.group ? "group" : "text",
    createdAt: "2026-12-08T12:00:00Z",
    text: "ask",
    context: from.context ? { group_id: from.context, group_title: "Page", scope_key: null } : null,
    state: "completed",
    outcome: { generation: "gen", turn_id: turn, status: "completed", text: "answer", error: "" },
    resultAt: "2026-12-08T12:01:00Z",
    outcomeShownLater: false,
    notStartedReason: "",
    sourceMissing: false,
    group: from.group
      ? {
          input: {
            group_id: from.group,
            group_generation: "g-gen",
            event_id: `ev-${id}`,
            sender: { kind: "user" },
            reply_to: null,
          },
          message: from.source ?? available,
        }
      : null,
  };
}

it("names the Group when every request the answer covers comes from it", () => {
  const first = request("a", "t1", { group: "g1" });
  const last = request("b", "t1", { group: "g1" });
  expect(answerGroupId([first, last], last)).toBe("g1");
});

it("leaves the choice to the reader for typed requests, even with a page context", () => {
  const typed = request("a", "t1", { context: "g1" });
  expect(answerGroupId([typed], typed)).toBeNull();
});

it("leaves the choice to the reader when one answer covers several Groups or sources", () => {
  const fromOne = request("a", "t1", { group: "g1" });
  const fromOther = request("b", "t1", { group: "g2" });
  expect(answerGroupId([fromOne, fromOther], fromOther)).toBeNull();

  const typed = request("c", "t2");
  const fromGroup = request("d", "t2", { group: "g1" });
  expect(answerGroupId([typed, fromGroup], fromGroup)).toBeNull();
});

it("leaves the choice to the reader when the source message can no longer be read", () => {
  const gone = request("a", "t1", { group: "g1", source: { status: "unavailable" } });
  expect(answerGroupId([gone], gone)).toBeNull();
});

it("leaves the choice to the reader when the answer's turn may continue on an earlier page", () => {
  const first = request("a", "t1", { group: "g1" });
  expect(answerGroupId([first], first, true)).toBeNull();
  // Another fact loaded before the turn bounds it: its results were written together.
  const before = request("z", "t0", { group: "g2" });
  expect(answerGroupId([before, first], first, true)).toBe("g1");
  expect(answerGroupId([first], first, false)).toBe("g1");
});

it("ignores requests answered in other turns", () => {
  const other = request("a", "t0", { group: "g2" });
  const mine = request("b", "t1", { group: "g1" });
  expect(answerGroupId([other, mine], mine)).toBe("g1");
});
