import { describe, expect, it } from "vite-plus/test";

import { buildReplyComposerState } from "../../src/utils/chatReply";

type ReplyEvent = Parameters<typeof buildReplyComposerState>[0];
type ReplyGroupSettings = Parameters<typeof buildReplyComposerState>[3];

function typedFixture<T>(value: unknown): T {
  return value as unknown as T;
}

describe("buildReplyComposerState", () => {
  it("quotes the answered message's own text, not the text it quotes", () => {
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

    expect(state?.replyTarget.text).toBe("测试activity消息抖动");
  });

  it("leaves the quote empty when the answered message holds only files", () => {
    // The quote is sent to the recipient, who may not have been given the file.
    const state = buildReplyComposerState(
      typedFixture<ReplyEvent>({
        id: "evt-files",
        kind: "chat.message",
        by: "reviewer",
        data: {
          text: "",
          quote_text: "an earlier message",
          to: ["user"],
          attachments: [{ path: "state/blobs/a", title: "export.csv" }],
        },
      }),
      "g-demo",
      [],
      null,
    );

    expect(state?.replyTarget.text).toBe("");
  });

  it.each([{}, { dst_group_id: "g-remote", dst_to: ["dev"] }, { src_instance_id: "i-remote" }])(
    "never cuts an emoji at the end of a long quote in half (%o)",
    (route) => {
      const quoteOf = (text: string) =>
        buildReplyComposerState(
          typedFixture<ReplyEvent>({
            id: "evt-long",
            kind: "chat.message",
            by: "user",
            data: { text, to: ["dev"], ...route },
          }),
          "g-demo",
          [],
          null,
        )?.replyTarget.text;

      const hundred = "中".repeat(99) + "😀";
      expect(quoteOf(hundred)).toBe(hundred);
      expect(quoteOf(`${hundred}后面`)).toBe(`${hundred}...`);
    },
  );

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
