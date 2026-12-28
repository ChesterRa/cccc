import { expect, it } from "vite-plus/test";
import { usePinStore } from "../../features/pins/pinStore";
import type { LedgerEvent } from "../../types";
import { isChetAnswer } from "../../utils/chetIdentity";
import { matchesChatFilters, pinnedEmptyKey, shownChatFilter } from "./chatMessageFilters";

it("combines selected identities with OR and never matches a recipient or a similar name", () => {
  const senders = ["leader", "peer"];
  const event = { by: "leader", data: { to: ["other"] } } as LedgerEvent;
  expect(matchesChatFilters(event, "all", senders)).toBe(true);
  expect(matchesChatFilters({ ...event, by: "peer" }, "all", senders)).toBe(true);
  expect(
    matchesChatFilters(
      { ...event, by: "other", data: { to: ["leader"] } } as LedgerEvent,
      "all",
      senders,
    ),
  ).toBe(false);
  expect(matchesChatFilters({ ...event, by: "leader-2" }, "all", senders)).toBe(false);
  expect(matchesChatFilters({ ...event, by: "removed" }, "all", ["removed"])).toBe(true);
});

it("combines the sender set with the existing message categories using AND", () => {
  const reply = {
    by: "leader",
    data: { to: ["user"], message_mode: "request_reply" },
  } as LedgerEvent;
  expect(matchesChatFilters(reply, "user", ["leader", "peer"])).toBe(true);
  expect(matchesChatFilters(reply, "user", [])).toBe(true);
  expect(matchesChatFilters(reply, "user", ["user"])).toBe(false);
  expect(matchesChatFilters({ ...reply, by: "user" }, "all", ["user", "peer"])).toBe(true);
  expect(matchesChatFilters(reply, "all", [])).toBe(true);
});

it("shows what Chet wrote in the Group: an answer for the user, and a reply that leaves it to them", () => {
  const answer = {
    kind: "chat.message",
    by: "svc:chet",
    data: {
      text: "Selected A: Yes",
      to: ["leader"],
      reply_to: "ask",
      _cccc_chet_group_generation: "gen",
      _cccc_chet_on_behalf_of: "user",
    },
  } as LedgerEvent;
  const reply = {
    kind: "chat.message",
    by: "svc:chet",
    data: {
      text: "Publishing waits for the user.",
      to: ["leader"],
      reply_to: "ask",
      _cccc_chet_group_generation: "gen",
    },
  } as LedgerEvent;
  expect([answer, reply].map(isChetAnswer)).toEqual([true, false]);
  for (const spoken of [answer, reply]) {
    expect(matchesChatFilters(spoken, "user", [])).toBe(true);
    expect(matchesChatFilters(spoken, "user", ["leader"])).toBe(false);
    expect(matchesChatFilters({ ...spoken, by: "peer" }, "user", [])).toBe(false);
  }
  const elsewhere = { ...reply, data: { to: ["leader"], dst_group_id: "g2" } } as LedgerEvent;
  expect(matchesChatFilters(elsewhere, "user", [])).toBe(false);
});

it("matches Pinned by the Group's pins, combined with the sender set", () => {
  usePinStore.getState().replace("g1", [{ event_id: "e1", pinned_at: "2026-11-03T00:00:00Z" }]);
  const pinned = { id: "e1", group_id: "g1", by: "leader", data: {} } as LedgerEvent;
  expect(matchesChatFilters(pinned, "pinned", [])).toBe(true);
  expect(matchesChatFilters(pinned, "pinned", ["leader", "peer"])).toBe(true);
  expect(matchesChatFilters(pinned, "pinned", ["peer"])).toBe(false);
  expect(matchesChatFilters({ ...pinned, id: "e2" }, "pinned", [])).toBe(false);
  expect(matchesChatFilters({ ...pinned, group_id: "g2" }, "pinned", [])).toBe(false);
});

it("shows All for a stored filter whose tab is not offered", () => {
  const all = { pinned: true, attachments: true };
  expect(shownChatFilter("pinned", all)).toBe("pinned");
  expect(shownChatFilter("pinned", { ...all, pinned: false })).toBe("all");
  expect(shownChatFilter("attachments", all)).toBe("attachments");
  // An exhibit shows no filter tabs, so a remembered Attachments view would have no way out.
  expect(shownChatFilter("attachments", { ...all, attachments: false })).toBe("all");
  expect(shownChatFilter("user", { pinned: false, attachments: false })).toBe("user");
});

it("says a Group has no pinned messages only when it has none", () => {
  expect(pinnedEmptyKey(false, 0)).toBe("pins.empty");
  // Not known yet is not none.
  expect(pinnedEmptyKey(false, null)).toBeUndefined();
  // Two pins exist, but the sender filter hides them or they can no longer be read.
  expect(pinnedEmptyKey(false, 2)).toBeUndefined();
  expect(pinnedEmptyKey(true, 2)).toBe("pins.loadFailed");
});

it("keeps only chat messages that carry attachments under Attachments, combined with senders", () => {
  const file = { path: "state/blobs/0123_report.pdf", title: "report.pdf" };
  const message = {
    kind: "chat.message",
    by: "leader",
    data: { text: "see the report", attachments: [file] },
  } as LedgerEvent;
  expect(matchesChatFilters(message, "attachments", [])).toBe(true);
  expect(matchesChatFilters(message, "attachments", ["leader"])).toBe(true);
  expect(matchesChatFilters(message, "attachments", ["peer"])).toBe(false);
  expect(
    matchesChatFilters({ ...message, data: { text: "x", attachments: [] } }, "attachments", []),
  ).toBe(false);
  expect(
    matchesChatFilters({ ...message, data: { text: "x", attachments: "a" } }, "attachments", []),
  ).toBe(false);
  expect(matchesChatFilters({ ...message, kind: "system.notify" }, "attachments", [])).toBe(false);
});
