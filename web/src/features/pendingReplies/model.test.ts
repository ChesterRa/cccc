import { describe, expect, it } from "vite-plus/test";
import type { LedgerEvent, LedgerEventStatusPayload } from "../../types";
import { createInstance } from "i18next";
import en from "../../i18n/locales/en/chat.json";
import ja from "../../i18n/locales/ja/chat.json";
import zh from "../../i18n/locales/zh/chat.json";
import {
  localizedAnswerReceipt,
  matchesSubmittedAnswer,
  matchesSubmittedFiles,
  optionDisplayLabel,
  parseQuestion,
  pendingReplyView,
  questionDisplayParts,
  recordedOption,
  recordedQuestionText,
} from "./model";

const question = {
  v: 1,
  context: "Context",
  prompt: "Where?",
  options: [
    { id: "A", label: "Here", consequence: "Fast" },
    { id: "B", label: "There" },
  ],
  recommended: { option_id: "A", reason: "Fewer steps" },
};
const event: LedgerEvent = {
  id: "request",
  kind: "chat.message",
  by: "worker",
  data: { text: "Complete fallback", to: ["user"], message_mode: "request_reply", question },
};
const pending: LedgerEventStatusPayload = {
  obligation_status: {
    user: { reply_requested: true, replied: false, cancelled: false, delivery_state: "" },
  },
  user_request: { question: "valid", requester: "available" },
};

describe("pending user reply projection", () => {
  it("never treats missing status or another recipient as an open request", () => {
    expect(pendingReplyView(event)).toEqual({ state: "unknown", question: null });
    expect(
      pendingReplyView({ ...event, data: { message_mode: "request_reply", to: ["peer"] } }),
    ).toBeNull();
    expect(pendingReplyView({ ...event, by: "user" }, pending)).toBeNull();
  });

  it("only offers a cross-group request to its receiving Group", () => {
    const audit = {
      ...event,
      data: {
        to: ["user"],
        message_mode: "send" as const,
        dst_group_id: "other",
        dst_message_mode: "request_reply" as const,
        dst_to: ["user"],
      },
    };
    expect(pendingReplyView(audit)).toBeNull();
    expect(pendingReplyView(audit, pending)).toBeNull();
    const delivered = {
      ...event,
      by: "origin::worker",
      data: { ...event.data, src_group_id: "origin" },
    };
    expect(pendingReplyView(delivered)).toEqual({ state: "unknown", question: null });
    expect(pendingReplyView(delivered, pending)?.state).toBe("pending");
  });

  it("uses the daemon's user obligation and validated question", () => {
    expect(pendingReplyView(event, pending)).toEqual({ state: "pending", question });
    const user = pending.obligation_status!.user;
    expect(
      pendingReplyView(event, {
        ...pending,
        obligation_status: { user: { ...user, replied: true } },
      })?.state,
    ).toBe("answered");
    expect(
      pendingReplyView(event, {
        ...pending,
        obligation_status: { user: { ...user, cancelled: true } },
      })?.state,
    ).toBe("withdrawn");
    expect(
      pendingReplyView(event, {
        ...pending,
        obligation_status: { user: { ...user, cancelled: true } },
        user_request: {
          question: "valid",
          requester: "unavailable",
          cancel_reason: "requester_removed",
        },
      }),
    ).toEqual({ state: "withdrawn", question, cancelReason: "requester_removed" });
    expect(
      pendingReplyView(event, {
        ...pending,
        obligation_status: { user: { ...user, replied: true } },
        user_request: {
          question: "valid",
          requester: "available",
          cancel_reason: "requester_removed",
        },
      }),
    ).toEqual({ state: "answered", question });
    expect(
      pendingReplyView(event, {
        ...pending,
        obligation_status: { user: { ...user, replied: true, cancelled: true } },
      })?.state,
    ).toBe("unknown");
  });

  it("retains explicit unavailable and unsupported requester states", () => {
    for (const requester of ["unavailable", "unknown", "unsupported"] as const) {
      expect(
        pendingReplyView(event, { ...pending, user_request: { question: "valid", requester } })
          ?.state,
      ).toBe(requester === "unknown" ? "requesterUnknown" : requester);
    }
  });

  it("uses full text for unknown question versions and never invents options", () => {
    const malformed = { ...event, data: { ...event.data, question: { ...question, v: 2 } } };
    expect(pendingReplyView(malformed, pending)).toEqual({ state: "unknown", question: null });
    expect(
      pendingReplyView(malformed, {
        ...pending,
        user_request: { question: "unavailable", requester: "available" },
      }),
    ).toEqual({ state: "pending", question: null });
  });

  it("rejects duplicated or invalid option IDs and recommendations", () => {
    expect(
      parseQuestion({ ...question, options: [question.options[0], question.options[0]] }),
    ).toBeNull();
    expect(
      parseQuestion({ ...question, recommended: { option_id: "C", reason: "No" } }),
    ).toBeNull();
    const option = (id: string) => ({ id, label: `Option ${id}` });
    expect(parseQuestion({ ...question, options: [option("A")] })).toBeNull();
    expect(
      parseQuestion({
        ...question,
        options: ["A", "B", "C", "D"].map(option),
        recommended: { option_id: "D", reason: "Last" },
      })?.options.map((item) => item.id),
    ).toEqual(["A", "B", "C", "D"]);
    expect(
      parseQuestion({ ...question, options: ["A", "B", "C", "D", "E"].map(option) }),
    ).toBeNull();
    expect(parseQuestion({ v: 1, prompt: "Text only", options: [] })).toEqual({
      v: 1,
      prompt: "Text only",
      options: [],
    });
    expect(parseQuestion({ v: 1, prompt: "Text only" })).toEqual({
      v: 1,
      prompt: "Text only",
      options: [],
    });
  });

  it("renders the recorded question without the instruction to answer", () => {
    const parsed = parseQuestion(question)!;
    const text = recordedQuestionText(parsed, "Recommended");
    expect(text).toBe(
      "Context\n\nWhere?\n\nA. Here — Fast\nB. There\nRecommended: A — Fewer steps",
    );
    expect(text).not.toContain("Reply with");
  });

  it("shows a question repeated in its context only once", () => {
    const ask = (context: string) => parseQuestion({ ...question, context })!;
    expect(questionDisplayParts(ask("Where?"))).toEqual(["Where?"]);
    expect(questionDisplayParts(ask("  Where?\n"))).toEqual(["Where?"]);
    expect(questionDisplayParts(ask("Background.\n\nWhere?"))).toEqual(["Background.", "Where?"]);
    // Blank lines before the repeated paragraph stay as written.
    expect(questionDisplayParts(ask("Run:\n\n```\na\n\n\n  b\n```\n \nWhere?"))).toEqual([
      "Run:\n\n```\na\n\n\n  b\n```",
      "Where?",
    ]);
    expect(questionDisplayParts(ask("Where? Background."))).toEqual([
      "Where? Background.",
      "Where?",
    ]);
    expect(questionDisplayParts(parseQuestion({ v: 1, prompt: "Where?" })!)).toEqual(["Where?"]);
    expect(recordedQuestionText(ask("Where?"), "Recommended")).toBe(
      "Where?\n\nA. Here — Fast\nB. There\nRecommended: A — Fewer steps",
    );
  });

  it("only accepts a reply that records the submitted answer and matching text", () => {
    const parsed = parseQuestion(question)!;
    const reply: LedgerEvent = {
      kind: "chat.message",
      by: "user",
      data: {
        reply_to: "request",
        to: ["worker"],
        message_mode: "send",
        answer: { v: 1, option_id: "B" },
        text: "Selected B: There",
      },
    };
    expect(recordedOption(parsed, "request", "worker", reply)).toMatchObject({
      id: "B",
      label: "There",
    });
    expect(matchesSubmittedAnswer(parsed, { v: 1, option_id: "B" }, reply)).toBe(true);
    const chet = { ...reply, by: "svc:chet" };
    expect(recordedOption(parsed, "request", "worker", chet)).toBeNull();
    expect(
      recordedOption(parsed, "request", "worker", {
        ...chet,
        data: {
          ...chet.data,
          _cccc_chet_group_generation: "original-group-generation",
          _cccc_chet_on_behalf_of: "user",
        },
      }),
    ).toMatchObject({ id: "B", label: "There" });
    const wrong = { ...reply, data: { ...reply.data, text: "Selected A: Here" } };
    expect(recordedOption(parsed, "request", "worker", wrong)).toBeNull();
    expect(matchesSubmittedAnswer(parsed, { v: 1, option_id: "B" }, wrong)).toBe(false);
    expect(matchesSubmittedAnswer(parsed, { v: 1, option_id: "A" }, reply)).toBe(false);
    const plain = { ...reply, data: { reply_to: "request", message_mode: "send", text: "words" } };
    expect(matchesSubmittedAnswer(null, { v: 1, text: "words" }, plain)).toBe(true);
    expect(matchesSubmittedAnswer(parsed, { v: 1, text: "words" }, plain)).toBe(false);
  });

  it("records a choice with a note, and only with its own note and text", () => {
    const parsed = parseQuestion(question)!;
    const note = "But only after the review.\n\nNote: kept as written";
    const reply: LedgerEvent = {
      kind: "chat.message",
      by: "user",
      data: {
        reply_to: "request",
        to: ["worker"],
        message_mode: "send",
        answer: { v: 2, option_id: "B", note },
        text: `Selected B: There\n\nNote: ${note}`,
      },
    };
    expect(recordedOption(parsed, "request", "worker", reply)).toMatchObject({ id: "B" });
    expect(matchesSubmittedAnswer(parsed, { v: 2, option_id: "B", note }, reply)).toBe(true);
    // Another note, a plain choice, or the note's text missing never matches.
    expect(matchesSubmittedAnswer(parsed, { v: 2, option_id: "B", note: "other" }, reply)).toBe(
      false,
    );
    expect(matchesSubmittedAnswer(parsed, { v: 1, option_id: "B" }, reply)).toBe(false);
    const bare = { ...reply, data: { ...reply.data, text: "Selected B: There" } };
    expect(recordedOption(parsed, "request", "worker", bare)).toBeNull();
    expect(matchesSubmittedAnswer(parsed, { v: 2, option_id: "B", note }, bare)).toBe(false);
    const extra = {
      ...reply,
      data: { ...reply.data, answer: { v: 2, option_id: "B", note, text: "x" } },
    };
    expect(recordedOption(parsed, "request", "worker", extra)).toBeNull();
  });
});

// Labels as requesters wrote them; the contracts test uses the same cases.
describe("displayed option labels", () => {
  it.each([
    ["A", "A. 会话运行中自动送回", "会话运行中自动送回"],
    ["A", "A：放到标题旁（左上）", "放到标题旁（左上）"],
    ["A", "A 单独提交，标准库作为下一个里程碑", "单独提交，标准库作为下一个里程碑"],
    ["B", "B. 交给 waterbang", "交给 waterbang"],
    ["C", "C、分开做", "分开做"],
    ["D", "D）这一版不做", "这一版不做"],
    ["A", "A) Ship now", "Ship now"],
    ["B", "B: Wait", "Wait"],
    ["B", "B Files 挪到左栏", "B Files 挪到左栏"],
    ["B", "A 之外，再加写测试、做图片两格。", "A 之外，再加写测试、做图片两格。"],
    ["C", "B：所有入口一次改完", "B：所有入口一次改完"],
    ["A", "A — Ship now", "Ship now"],
    ["B", "B – 以后再说", "以后再说"],
    ["A", "A—B testing", "A—B testing"],
    ["A", "A —x", "A —x"],
    ["A", "A.M. slot", "A.M. slot"],
    ["A", "A team", "A team"],
    ["A", "A/B test", "A/B test"],
    ["A", "Apple", "Apple"],
    ["A", "A.", "A."],
    ["A", "A", "A"],
    ["A", "A\u0085中文", "中文"],
    ["A", "A\uFEFF中文", "A\uFEFF中文"],
  ])("shows %s %s as %s", (id, label, expected) => {
    expect(optionDisplayLabel(id, label)).toBe(expected);
  });

  it("drops a repeated letter where the client prints it, and matches answers as stored", () => {
    const lettered = {
      v: 1,
      prompt: "Which?",
      options: [
        { id: "A", label: "A. 现在做" },
        { id: "B", label: "B. 以后再说" },
      ],
    };
    const parsed = parseQuestion(lettered);
    expect(parsed).not.toBeNull();
    expect(recordedQuestionText(parsed!, "Recommended")).toBe("Which?\n\nA. 现在做\nB. 以后再说");
    const labels = { selected: (id: string) => `已选 ${id}：`, other: "其他：", note: "补充：" };
    const text = "Selected A: A. 现在做";
    expect(localizedAnswerReceipt({ answer: { v: 1, option_id: "A" }, text }, text, labels)).toBe(
      "已选 A：现在做",
    );
    const noted = "Selected B: B. 以后再说\n\nNote: 下周";
    expect(
      localizedAnswerReceipt(
        { answer: { v: 2, option_id: "B", note: "下周" }, text: noted },
        noted,
        labels,
      ),
    ).toBe("已选 B：以后再说\n\n补充：下周");
  });
});

describe("answer receipt prefixes", () => {
  const labels = { selected: (id: string) => `已选 ${id}：`, other: "其他：", note: "补充：" };
  const receipt = (answer: unknown, text: string) =>
    localizedAnswerReceipt({ answer, text }, text, labels);

  it("localizes every option and a free answer beside options, without the question", () => {
    for (const id of ["A", "B", "C", "D"]) {
      expect(receipt({ v: 1, option_id: id }, `Selected ${id}: Label ${id}`)).toBe(
        `已选 ${id}：Label ${id}`,
      );
    }
    expect(receipt({ v: 1, text: "Later, with finance" }, "Other: Later, with finance")).toBe(
      "其他：Later, with finance",
    );
  });

  it("localizes a choice with a note, keeping the note as written", () => {
    expect(
      receipt(
        { v: 2, option_id: "B", note: "Two lines\nhere" },
        "Selected B: There\n\nNote: Two lines\nhere",
      ),
    ).toBe("已选 B：There\n\n补充：Two lines\nhere");
    // The text must hold exactly that note after exactly that choice.
    expect(receipt({ v: 2, option_id: "B", note: "x" }, "Selected B: There\n\nNote: y")).toBeNull();
    expect(receipt({ v: 2, option_id: "B", note: "x" }, "Selected A: There\n\nNote: x")).toBeNull();
    expect(receipt({ v: 2, option_id: "B", note: "x" }, "Selected B: \n\nNote: x")).toBeNull();
    expect(
      receipt({ v: 2, option_id: "B", note: "x", text: "y" }, "Selected B: There\n\nNote: x"),
    ).toBeNull();
  });

  it("shows anything else as written", () => {
    // A free answer to a question without options has no prefix to replace.
    expect(receipt({ v: 1, text: "Just this" }, "Just this")).toBeNull();
    expect(receipt({ v: 2, option_id: "A" }, "Selected A: Here")).toBeNull();
    expect(receipt({ v: 1, option_id: "A", note: "x" }, "Selected A: Here")).toBeNull();
    expect(receipt({ v: 1, option_id: "A", text: "Here" }, "Selected A: Here")).toBeNull();
    expect(receipt({ v: 1, option_id: "" }, "Selected : Here")).toBeNull();
    expect(receipt({ v: 1, option_id: "B" }, "Selected A: Here")).toBeNull();
    expect(receipt({ v: 1, option_id: "A" }, "Selected A: ")).toBeNull();
    expect(receipt({ v: 1, text: "y" }, "Other: x")).toBeNull();
    expect(receipt("not an answer", "Selected A: Here")).toBeNull();
    expect(localizedAnswerReceipt(null, "Selected A: Here", labels)).toBeNull();
  });

  it.each(["en", "zh", "ja"])("has %s prefixes for the receipt", async (language) => {
    const i18n = createInstance();
    await i18n.init({
      lng: language,
      resources: { en: { translation: en }, zh: { translation: zh }, ja: { translation: ja } },
    });
    const selected = String(i18n.t("answerReceiptSelected", { id: "C" }));
    const other = String(i18n.t("answerReceiptOther"));
    expect(selected).toContain("C");
    expect(selected).not.toContain("answerReceipt");
    expect(other).not.toContain("answerReceipt");
    if (language === "en") {
      expect(`${selected}Third`).toBe("Selected C: Third");
      expect(`${other}Later`).toBe("Other: Later");
    }
    for (const key of [
      "pendingReply.requesterRemoved",
      "pendingReply.closeRequest",
      "pendingReply.closing",
      "pendingReply.closeFailed",
    ]) {
      const text = String(i18n.t(key));
      expect(text).not.toBe(key);
      expect(text.trim().length).toBeGreaterThan(0);
    }
  });
});

it("matches the files a reply stored by count and size, in order", () => {
  const files = [new File(["abc"], "a.txt"), new File(["de"], "b.txt")];
  const reply = (attachments?: unknown) =>
    ({
      id: "reply",
      kind: "chat.message",
      data: attachments === undefined ? {} : { attachments },
    }) as LedgerEvent;
  expect(matchesSubmittedFiles([], reply())).toBe(true);
  expect(matchesSubmittedFiles([], reply([]))).toBe(true);
  expect(matchesSubmittedFiles([], reply([{ bytes: 3 }]))).toBe(false);
  // The stored title can differ from the picked name, so only the order and sizes decide.
  expect(
    matchesSubmittedFiles(files, reply([{ title: "a (1).txt", bytes: 3 }, { bytes: 2 }])),
  ).toBe(true);
  expect(matchesSubmittedFiles(files, reply([{ bytes: 2 }, { bytes: 3 }]))).toBe(false);
  expect(matchesSubmittedFiles(files, reply([{ bytes: 3 }]))).toBe(false);
  expect(matchesSubmittedFiles(files, reply())).toBe(false);
});
