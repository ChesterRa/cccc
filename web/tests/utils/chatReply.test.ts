import { describe, expect, it } from "vite-plus/test";

import { buildReplyComposerState } from "../../src/utils/chatReply";

type ReplyEvent = Parameters<typeof buildReplyComposerState>[0];
type ReplyGroupSettings = Parameters<typeof buildReplyComposerState>[3];

function typedFixture<T>(value: unknown): T {
  return value as unknown as T;
}

describe("buildReplyComposerState", () => {
  it("prefers existing quote_text over message text when building a reply target", () => {
    const state = buildReplyComposerState(
      typedFixture<ReplyEvent>({
        id: "evt-1",
        kind: "chat.message",
        by: "user",
        data: {
          text: "测试activity消息抖动",
          quote_text: "为什么activity 会出现再消失，当前抖动太严重了",
          to: ["reviewer"],
        },
      }),
      "g-demo",
      [],
      null,
    );

    expect(state?.replyTarget.text).toBe("为什么activity 会出现再消失，当前抖动太严重了");
  });

  it("targets the original recipients when replying to a user-authored message", () => {
    const state = buildReplyComposerState(
      typedFixture<ReplyEvent>({
        id: "evt-2",
        kind: "chat.message",
        by: "user",
        data: { text: "问一问对方本周做了什么", to: ["@foreman"] },
      }),
      "g-demo",
      [],
      typedFixture<ReplyGroupSettings>({ default_send_to: "foreman" }),
    );

    expect(state?.toText).toBe("@foreman");
    expect(state?.replyTarget.by).toBe("@foreman");
  });

  it("preserves remote destination routing when replying to a cross-group source message", () => {
    const state = buildReplyComposerState(
      typedFixture<ReplyEvent>({
        id: "evt-remote-source",
        kind: "chat.message",
        by: "user",
        data: {
          text: "发给远端 foreman 的消息",
          to: ["user"],
          dst_group_id: "g_7e3d34fa5b06",
          dst_to: ["@foreman"],
        },
      }),
      "g-local",
      [],
      typedFixture<ReplyGroupSettings>({ default_send_to: "foreman" }),
    );

    expect(state?.destGroupId).toBe("g-local");
    expect(state?.toText).toBe("");
    expect(state?.replyTarget?.crossGroup).toEqual({
      groupId: "g_7e3d34fa5b06",
      direction: "outgoing",
      to: ["@foreman"],
    });
  });

  it("keeps the local reply anchor separate from the destination", () => {
    const state = buildReplyComposerState(
      typedFixture<ReplyEvent>({
        id: "evt-local-source-only",
        kind: "chat.message",
        by: "user",
        data: {
          text: "发给远端 foreman 的消息",
          to: ["user"],
          dst_group_id: "g_remote",
          dst_to: ["@foreman"],
        },
      }),
      "g-local",
      [],
      typedFixture<ReplyGroupSettings>({ default_send_to: "foreman" }),
    );

    expect(state?.replyTarget?.eventId).toBe("evt-local-source-only");
    expect(state?.replyTarget?.crossGroup).toEqual({
      groupId: "g_remote",
      direction: "outgoing",
      to: ["@foreman"],
    });
  });
});
