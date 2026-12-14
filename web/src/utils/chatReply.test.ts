import { describe, expect, it } from "vite-plus/test";

import { buildReplyComposerState } from "./chatReply";
import type { LedgerEvent } from "../types";

describe("buildReplyComposerState", () => {
  it("takes the destination audience and the selected message, not its ancestor", () => {
    const state = buildReplyComposerState(
      {
        id: "local-copy",
        kind: "chat.message",
        by: "user",
        data: {
          text: "reply again",
          quote_text: "earlier",
          dst_group_id: "other",
          to: ["user"],
          dst_to: ["peer", "second"],
        },
      },
      "here",
      [],
      null,
    );
    expect(state).toMatchObject({
      destGroupId: "here",
      toText: "",
      replyTarget: {
        eventId: "local-copy",
        text: "reply again",
        crossGroup: { groupId: "other", to: ["peer", "second"], direction: "outgoing" },
      },
    });
  });

  it("distinguishes a delivered copy from an ordinary local forward with the same source", () => {
    const data = {
      src_group_id: "other",
      src_event_id: "original",
      to: ["user"],
      attachments: [{ title: "invoice.pdf" }],
    };
    const event = { id: "local", kind: "chat.message", by: "other::peer", data };
    expect(buildReplyComposerState(event, "here", [], null)).toMatchObject({
      toText: "",
      replyTarget: {
        eventId: "local",
        text: "invoice.pdf",
        crossGroup: { groupId: "other", to: ["peer"], direction: "incoming" },
      },
    });
    const forward = buildReplyComposerState(
      { ...event, by: "user", data: { ...data, to: ["local-peer"] } },
      "here",
      [],
      null,
    );
    expect(forward?.toText).toBe("local-peer");
    expect(forward?.replyTarget.crossGroup).toBeUndefined();
  });

  it.each([
    { by: "user", data: { dst_group_id: "other", to: ["user"] } },
    { by: "user", data: { dst_group_id: "other", to: ["user"], dst_to: [] } },
    { by: "user", data: { dst_group_id: "other", dst_to: ["peer", " "] } },
    { by: "other::peer", data: { src_group_id: "other" } },
  ])("does not guess a missing audience or source in $data", ({ by, data }) => {
    expect(
      buildReplyComposerState({ id: "copy", kind: "chat.message", by, data }, "here", [], null),
    ).toBeNull();
  });

  it("keeps a migrated delivery addressed to its source, even with a namesake here", () => {
    const state = buildReplyComposerState(
      {
        id: "here-copy",
        kind: "chat.message",
        by: "peer",
        data: {
          src_group_id: "other",
          src_event_id: "original",
          client_id: "cross_group:original:here",
          to: ["user"],
        },
      },
      "here",
      [{ id: "peer" } as never],
      null,
    );
    expect(state?.replyTarget.crossGroup).toEqual({
      groupId: "other",
      direction: "incoming",
      to: ["peer"],
    });
  });

  it("replies to canonical recipients from a Rust cross-group source event", () => {
    const event: LedgerEvent = {
      id: "evt_source",
      kind: "chat.message",
      by: "user",
      data: { text: "hello remote", to: ["@foreman"], dst_group_id: "g_remote" },
    };

    const state = buildReplyComposerState(event, "g_local", [], {
      default_send_to: "broadcast",
    } as never);

    expect(state?.destGroupId).toBe("g_local");
    expect(state?.toText).toBe("");
    expect(state?.replyTarget.crossGroup).toEqual({
      groupId: "g_remote",
      to: ["@foreman"],
      direction: "outgoing",
    });
  });

  it("disables replies to retired Group Bridge messages", () => {
    const event: LedgerEvent = {
      id: "evt_local",
      kind: "chat.message",
      by: "group_bridge:peer_remote",
      data: {
        text: "hello from remote",
        to: ["@foreman"],
        source_platform: "group_bridge_session",
        source_user_id: "peer_remote",
        src_group_id: "g_remote",
        src_event_id: "evt_remote",
      },
    };

    const state = buildReplyComposerState(event, "g_local", [], {
      default_send_to: "foreman",
    } as never);

    expect(state).toBeNull();
  });

  it("does not route historical remote replies to a same-ID local Actor", () => {
    const event: LedgerEvent = {
      id: "evt_reply",
      kind: "chat.message",
      by: "peer1",
      data: {
        text: "local actor reply",
        to: ["user"],
        reply_to: "evt_remote_copy",
        source_platform: "group_bridge_session",
        source_user_name: "Remote group",
        source_user_id: "peer_remote",
      },
    };

    const state = buildReplyComposerState(event, "g_local", [{ id: "peer1" } as never], {
      default_send_to: "foreman",
    } as never);

    expect(state).toBeNull();
  });
});

it.each([
  { src_instance_id: "other-instance", src_group_id: "g_local", src_event_id: "remote-event" },
  {
    dst_instance_id: "other-instance",
    dst_group_id: "g_local",
    dst_to: ["worker"],
    remote_event_id: "remote-event",
  },
])("keeps Connect replies anchored to the local event despite colliding Group IDs", (route) => {
  const state = buildReplyComposerState(
    {
      id: "local-event",
      kind: "chat.message",
      by: "user",
      data: { ...route, text: "question", to: ["worker"] },
    },
    "g_local",
    [{ id: "worker", title: "Unrelated local worker" } as never],
    undefined,
  );
  expect(state).toMatchObject({
    destGroupId: "g_local",
    toText: "",
    replyTarget: { eventId: "local-event" },
  });
  expect(state?.replyTarget.crossGroup).toBeUndefined();
});

it("leaves a reply to Chet without recipients, naming Chet only for this Group's current marker", () => {
  const event = (marker: string) => ({
    id: "chet-event",
    kind: "chat.message",
    by: "svc:chet",
    data: { text: "Please check the build.", to: ["user"], _cccc_chet_group_generation: marker },
  });
  const reply = (marker: string) =>
    buildReplyComposerState(
      event(marker),
      "g_local",
      [],
      { default_send_to: "foreman" } as never,
      "gen-2",
    );
  expect(reply("gen-2")).toMatchObject({
    toText: "",
    replyTarget: { eventId: "chet-event", by: "Chet", toChet: true },
  });
  // A copied or stale message keeps its bare principal, and still falls back to no one.
  expect(reply("gen-1")).toMatchObject({
    toText: "",
    replyTarget: { eventId: "chet-event", by: "svc:chet", toChet: true },
  });
  // A reply to anyone else can still go as Mail.
  const other = buildReplyComposerState(
    { id: "m1", kind: "chat.message", by: "peer", data: { text: "hi", to: ["user"] } },
    "g_local",
    [{ id: "peer" }] as never,
    { default_send_to: "foreman" } as never,
    "gen-2",
  );
  expect(other?.replyTarget.toChet).toBeUndefined();
});

it("addresses a correction to the requester after a Chet answer in this Group", () => {
  const event: LedgerEvent = {
    id: "answer",
    kind: "chat.message",
    by: "svc:chet",
    data: { to: ["peer"], _cccc_chet_group_generation: "gen-2", _cccc_chet_on_behalf_of: "user" },
  };
  const reply = buildReplyComposerState(event, "g_local", [], undefined, "gen-2");
  expect(reply?.toText).toBe("peer");
  expect(reply?.replyTarget.toChet).toBeUndefined();
  expect(buildReplyComposerState(event, "g_local", [], undefined, "other")?.toText).toBe("");
});

it("keeps a departed sender explicit instead of routing a reply to the original human audience", () => {
  const state = buildReplyComposerState(
    {
      id: "old-message",
      kind: "chat.message",
      by: "departed",
      data: { text: "hello", to: ["user"] },
    },
    "g_local",
    [{ id: "current" }] as never,
    { default_send_to: "foreman" } as never,
  );
  expect(state?.toText).toBe("departed");
  expect(state?.replyTarget.by).toBe("departed");
});
