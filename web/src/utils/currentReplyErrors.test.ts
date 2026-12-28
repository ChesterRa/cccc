import { describe, expect, it } from "vite-plus/test";
import type { Actor, LedgerEvent } from "../types";
import {
  currentErrorDetail,
  currentRecipientErrors,
  currentReplyAttention,
  sameTerminalNotice,
} from "./currentReplyErrors";

const error: Actor = {
  id: "builder",
  created_at: "2026-01-01T00:00:00Z",
  running: true,
  effective_working_state: "error",
  effective_working_reason: "Rate limit exceeded",
  runtime: "codex",
};
const pending = {
  reply_requested: true,
  replied: false,
  cancelled: false,
  delivery_state: "accepted",
};
const request: LedgerEvent = {
  id: "first",
  ts: "2026-01-02T00:00:00Z",
  group_id: "g",
  kind: "chat.message",
  by: "user",
  data: { message_mode: "request_reply", to: ["@all"] },
  _obligation_status: { builder: pending, reviewer: pending, helper: pending },
};

describe("current member errors beside reply requests", () => {
  it("marks a local handoff once and gives the same recipient in the detail", () => {
    const lead: Actor = { ...error, id: "lead", effective_working_state: "working" };
    const review = {
      ...request,
      by: "lead",
      id: "review",
      data: { text: "Review it", to: ["builder"], message_mode: "send" },
      _obligation_status: { builder: { ...pending, reply_requested: false } },
    } as LedgerEvent;
    const actors = [lead, error];
    expect(currentRecipientErrors("g", review, actors)).toEqual([error]);
    expect(currentReplyAttention("g", [request, review], actors)).toEqual(
      new Map([["review", { errors: ["builder"] }]]),
    );
    for (const change of [{ src_group_id: "g2" }, { hidden: true }, { message_mode: "mail" }]) {
      const other = { ...review, data: { ...review.data, ...change } } as LedgerEvent;
      expect(currentRecipientErrors("g", other, actors)).toEqual([]);
      expect(currentReplyAttention("g", [other], actors).size).toBe(0);
    }
  });

  it("shows a held handoff once, preferring a held user message and tracking changes", () => {
    const lead: Actor = { id: "lead" };
    const waiting = { ...error, runtime_confirmation_required: true, runtime: "claude" };
    const held = {
      ...request,
      _obligation_status: { builder: { ...pending, delivery_state: "claimed" } },
    };
    const handoff = { ...held, id: "review", by: "lead" };
    const actors = [lead, waiting];
    const opened: string[] = [];
    const terminals = { visible: actors, open: (a: Actor) => opened.push(a.id) };
    const notices = currentReplyAttention("g", [held, handoff], actors, terminals);
    expect([...notices.keys()]).toEqual(["first"]);
    expect(notices.get("first")?.errors).toBeUndefined();
    notices.get("first")?.confirmations?.[0]?.open();
    expect(opened).toEqual(["builder"]);
    const alone = currentReplyAttention("g", [handoff], actors, terminals);
    expect(alone.get("review")?.confirmations?.map((entry) => entry.id)).toEqual(["builder"]);
    const failed = { ...waiting, runtime_confirmation_required: false };
    expect(
      currentReplyAttention("g", [handoff], [lead, failed], { ...terminals, visible: [failed] }),
    ).toEqual(new Map([["review", { errors: ["builder"] }]]));
    expect(currentReplyAttention("g", [held], actors, { ...terminals, visible: [] }).size).toBe(0);
    for (const change of [
      { replied: true },
      { cancelled: true },
      { delivery_state: "accepted" },
      { delivery_state: "ambiguous" },
    ]) {
      const next = {
        ...held,
        id: "later",
        _obligation_status: { builder: { ...held._obligation_status.builder, ...change } },
      };
      expect(currentReplyAttention("g", [held, next], actors, terminals).size).toBe(0);
    }
    const starting = {
      ...waiting,
      runtime_confirmation_required: false,
      effective_working_state: "waiting" as const,
      runtime_startup_input: { generation: "1" },
    };
    // Before its terminal is ready nothing was written to it, whatever it waits for.
    expect(
      currentReplyAttention("g", [held], [starting], { ...terminals, visible: [starting] })
        .get("first")
        ?.startup?.map((entry) => entry.id),
    ).toEqual(["builder"]);
  });

  it("marks the latest open request for each affected member independently", () => {
    const second = {
      ...request,
      id: "second",
      ts: "2026-01-09T00:00:00Z",
      _obligation_status: { builder: pending, reviewer: { ...pending, replied: true } },
    };
    const cancelled = {
      ...second,
      id: "third",
      _obligation_status: { builder: { ...pending, cancelled: true } },
    };
    const members = [
      error,
      { ...error, id: "reviewer", effective_working_state: "idle" },
      { ...error, id: "helper", effective_working_state: "working" },
    ];
    expect(currentReplyAttention("g", [request, second], members)).toEqual(
      new Map([["second", { errors: ["builder"] }]]),
    );
    expect(
      currentReplyAttention(
        "g",
        [request, second, cancelled],
        [error, { ...error, id: "reviewer" }],
      ).size,
    ).toBe(0);
    expect(currentRecipientErrors("g", request, members)).toEqual([error]);
    expect(currentRecipientErrors("g", cancelled, members)).toEqual([]);
  });

  it("offers the current startup terminal only for a send that has not reached it", () => {
    const actor: Actor = {
      ...error,
      effective_working_state: "waiting",
      runtime_startup_input: { generation: "pty-1" },
    };
    const status = {
      ...pending,
      reply_requested: false,
      delivery_state: "failed",
      waiting_reason: "not_submitted",
    };
    const sent: LedgerEvent = {
      ...request,
      data: { text: "Check this", message_mode: "send", to: ["builder"] },
      _obligation_status: { builder: status },
    };
    const terminals = { visible: [actor], open: () => {} };
    const notices = (next: LedgerEvent) =>
      currentReplyAttention("g", [sent, next], [actor], terminals);
    const latest = { ...sent, id: "second" };
    const claimed = { ...pending, reply_requested: false, delivery_state: "claimed" };
    for (const held of [status, claimed])
      expect([...notices({ ...latest, _obligation_status: { builder: held } }).keys()]).toEqual([
        "second",
      ]);
    expect(notices(latest).get("second")?.startup?.[0]).toMatchObject({
      id: "builder",
      generation: "pty-1",
    });
    expect(sameTerminalNotice(actor, actor)).toBe(true);
    expect(
      sameTerminalNotice(actor, { ...actor, runtime_startup_input: { generation: "pty-2" } }),
    ).toBe(false);
    expect(currentReplyAttention("g", [sent], [actor], { ...terminals, visible: [] }).size).toBe(0);
    const lead = { id: "lead" };
    const review = { ...sent, id: "review", by: "lead" };
    expect(
      currentReplyAttention("g", [review], [lead, actor], terminals).get("review")?.startup?.[0].id,
    ).toBe("builder");
    // Sent to a role: the receipt still names who held it, the line only who holds it now.
    const toForeman = { ...latest, data: { ...latest.data, to: ["@foreman"] } };
    for (const [role, shown] of [
      ["foreman", 1],
      ["peer", 0],
    ] as const)
      expect(
        currentReplyAttention(
          "g",
          [{ ...toForeman, _obligation_status: { builder: claimed } }],
          [{ ...actor, role }],
          { ...terminals, visible: [{ ...actor, role }] },
        ).size,
      ).toBe(shown);
    for (const change of [
      { delivery_state: "accepted" },
      { delivery_state: "ambiguous" },
      { waiting_reason: "member_disabled" },
      { waiting_reason: undefined },
      { replied: true },
      { cancelled: true },
    ]) {
      expect(
        notices({ ...latest, _obligation_status: { builder: { ...status, ...change } } }).size,
      ).toBe(0);
    }
    for (const change of [
      { enabled: false },
      { runtime_retired: true },
      { runtime_confirmation_paused: true },
      { runtime_startup_input: null },
    ]) {
      const hidden = { ...actor, ...change };
      expect(
        currentReplyAttention("g", [sent], [hidden], { ...terminals, visible: [hidden] }).size,
      ).toBe(0);
    }
  });

  it("links an unfinished start to the last waiting send, whether it came before or after exit", () => {
    const paused: Actor = {
      id: "builder",
      created_at: error.created_at,
      runtime: "claude",
      enabled: true,
      running: false,
      runtime_confirmation_paused: true,
    };
    const receipt = { ...pending, reply_requested: false, delivery_state: "" };
    const sent: LedgerEvent = {
      ...request,
      data: { text: "Check", message_mode: "send", to: ["builder"] },
      _obligation_status: { builder: receipt },
    };
    const beforeExit = {
      ...sent,
      id: "earlier",
      _obligation_status: {
        builder: {
          ...receipt,
          delivery_state: "failed",
          delivery_reason_code: "runtime_confirmation_paused",
          waiting_reason: "not_submitted",
        },
      },
    };
    const opened: string[] = [];
    const marks = (events: LedgerEvent[], actor = paused) =>
      currentReplyAttention("g", events, [actor], {
        visible: [actor],
        open: (a) => opened.push(a.id),
      });
    expect(marks([beforeExit]).get("earlier")?.confirmations?.[0]?.paused).toBe(
      "runtimeStartupInputPaused",
    );
    const latest = marks([beforeExit, sent]);
    expect([...latest.keys()]).toEqual(["first"]);
    latest.get("first")?.confirmations?.[0]?.open();
    expect(opened).toEqual(["builder"]);
    // The terminal can close while a message is still claimed for it: the line stays, its reason changes.
    const receiptIs = (delivery_state: string) => ({
      ...sent,
      _obligation_status: { builder: { ...receipt, delivery_state } },
    });
    const waiting: Actor = {
      ...paused,
      running: true,
      runtime_confirmation_paused: false,
      runtime_startup_input: { generation: "pty-1" },
    };
    expect(marks([receiptIs("claimed")], waiting).get("first")?.startup?.[0].id).toBe("builder");
    expect(marks([receiptIs("claimed")]).get("first")?.confirmations?.[0].paused).toBe(
      "runtimeStartupInputPaused",
    );
    for (const actor of [paused, waiting])
      expect(marks([receiptIs("accepted")], actor).size).toBe(0);
    const login = { ...paused, runtime_confirmation_pause_reason: "grok_login_required" };
    expect(marks([sent], login).get("first")?.confirmations?.[0]?.paused).toBe(
      "runtimeGrokLoginPaused",
    );
    expect(sameTerminalNotice(paused, paused)).toBe(true);
    expect(sameTerminalNotice(paused, login)).toBe(false);
    for (const change of [
      { runtime_confirmation_paused: false },
      { runtime_confirmation_paused: undefined },
      { running: true },
      { running: undefined },
      { enabled: false },
      { runtime_retired: true },
      { external_session_id: "outside" },
      { external_session_kind: "device" as const },
      { effective_runtime: "web_model" },
      { internal_kind: "helper" },
    ]) {
      const next = { ...paused, ...change };
      expect(marks([sent], next).size).toBe(0);
      expect(sameTerminalNotice(paused, next)).toBe(false);
    }
    for (const change of [
      { delivery_state: "accepted" },
      { delivery_state: "ambiguous" },
      { delivery_state: "failed" },
      { delivery_state: "withdrawn" },
      { replied: true },
      { cancelled: true },
    ]) {
      const newer = { ...sent, _obligation_status: { builder: { ...receipt, ...change } } };
      expect(marks([beforeExit, newer]).size).toBe(0);
    }
    expect(marks([{ ...sent, data: { ...sent.data, message_mode: "mail" } }]).size).toBe(0);
    expect(marks([{ ...sent, data: { text: "Historical", to: ["builder"] } }]).size).toBe(0);
    expect(marks([{ ...sent, by: "builder", id: "answer" }]).size).toBe(0);
    expect(marks([sent, { ...sent, by: "builder", id: "answer" }]).size).toBe(0);
    expect(marks([{ ...sent, ts: paused.created_at }]).size).toBe(0);
    expect(currentReplyAttention("g", [sent], [paused]).size).toBe(0);
  });

  it("says so when the saved conversation could not be reopened", () => {
    const member: Actor = {
      id: "builder",
      created_at: error.created_at,
      runtime: "claude",
      enabled: true,
      running: false,
      runtime_session_status: "resume_failed",
    };
    const reason = (change: Partial<Actor>, receipt: object = {}) => {
      const actor = { ...member, ...change };
      const sent = {
        ...request,
        id: "first",
        data: { text: "Check", message_mode: "send", to: ["builder"] },
        _obligation_status: {
          builder: {
            ...pending,
            reply_requested: false,
            delivery_state: "failed",
            waiting_reason: "not_submitted",
            ...receipt,
          },
        },
      } as LedgerEvent;
      const terminals = { visible: [actor], open: () => {} };
      return currentReplyAttention("g", [sent], [actor], terminals).get("first")?.confirmations?.[0]
        .paused;
    };
    expect(reason({})).toBe("runtimeResumeFailedTitle");
    expect(reason({}, { delivery_state: "", waiting_reason: undefined })).toBe(
      "runtimeResumeFailedTitle",
    );
    // What may already have arrived is never called waiting.
    for (const delivery_state of ["claimed", "accepted", "ambiguous", "withdrawn"])
      expect(reason({}, { delivery_state })).toBeUndefined();
    // Starting again helps none of these.
    for (const change of [
      { runtime_session_status: "usable" },
      { runtime_session_refused_reason: "resume_workspace" },
      { external_session_id: "claude:own" },
      { enabled: false },
      { running: true },
    ])
      expect(reason(change)).toBeUndefined();
  });

  it("checks the current recipient and an older receipt after a restart", () => {
    const member: Actor = {
      id: "builder",
      created_at: error.created_at,
      running: false,
      runtime_confirmation_paused: true,
    };
    const marks = (actor: Actor, to: string[], waiting_reason?: string, delivery_state = "") => {
      const sent: LedgerEvent = {
        ...request,
        data: { message_mode: "send", to, text: "Who can answer?" },
        _obligation_status: {
          builder: { ...pending, reply_requested: false, delivery_state, waiting_reason },
        },
      };
      return currentReplyAttention("g", [sent], [actor], { visible: [actor], open: () => {} });
    };
    const foreman = { ...member, role: "foreman" };
    const peer = { ...member, role: "peer" };
    expect(marks(peer, ["@foreman"]).size).toBe(0);
    expect(marks(foreman, ["@peers"]).size).toBe(0);
    expect(marks(foreman, ["@foreman"], "group_paused").has("first")).toBe(true);
    expect(marks(peer, ["@peers"], "group_stopped", "failed").has("first")).toBe(true);
    expect(marks(peer, ["@foreman", "builder"]).has("first")).toBe(true);
  });

  it("shares one mark across sends and requests and ignores transient activity", () => {
    const sent = {
      ...request,
      id: "ordinary",
      data: { text: "Fix this" },
      _obligation_status: { builder: { ...pending, reply_requested: false } },
    };
    const answer = {
      ...request,
      id: "response",
      by: "builder",
      data: { text: "Here is my progress" },
    };
    const members = [error, { ...error, id: "reviewer" }];
    const events = [request, sent];
    const expected = new Map([
      ["ordinary", { errors: ["builder"] }],
      ["first", { errors: ["reviewer"] }],
    ]);
    expect(currentReplyAttention("g", events, members)).toEqual(expected);
    expect(currentRecipientErrors("g", sent, members)).toEqual([error]);
    for (const change of [
      { _streaming: true },
      { kind: "runtime.delivery" },
      { data: { pending_placeholder: true, text: "..." } },
      { data: { message_mode: "mail", text: "draft" } },
      { group_id: "elsewhere" },
    ]) {
      expect(currentReplyAttention("g", [...events, { ...answer, ...change }], members)).toEqual(
        expected,
      );
    }
    expect(currentReplyAttention("g", [...events, answer], members)).toEqual(
      new Map([["first", { errors: ["reviewer"] }]]),
    );
    expect(currentReplyAttention("g", [request, answer], [error]).get("first")).toEqual({
      errors: ["builder"],
    });
  });
  it("never borrows a local error for other groups, unknown senders or replacement members", () => {
    for (const change of [
      { dst_group_id: "g2" },
      { dst_instance_id: "i2" },
      { src_instance_id: "i3" },
      { client_id: "cross_group:2" },
      { message_mode: "mail" },
    ]) {
      expect(
        currentReplyAttention("g", [{ ...request, data: { ...request.data, ...change } }], [error])
          .size,
      ).toBe(0);
    }
    for (const change of [
      { group_id: "g2" },
      { by: "peer" },
      { ts: undefined },
      { ts: error.created_at },
    ]) {
      expect(currentReplyAttention("g", [{ ...request, ...change }], [error]).size).toBe(0);
    }
    for (const change of [
      { created_at: "2026-01-04T00:00:00Z" },
      { created_at: undefined },
      { running: false },
      { external_session_id: "external" },
      { runtime: "web_model" },
      { effective_runtime: "grok_web_model" },
      { effective_working_state: "unknown" },
    ]) {
      expect(currentReplyAttention("g", [request], [{ ...error, ...change }]).size).toBe(0);
    }
  });
  it("honors explicit terminal reports and clears without displaying internal status codes", () => {
    const term: Actor = {
      ...error,
      effective_working_state: "waiting",
      effective_working_reason: "pty_running_state_unknown",
      terminal_program_status: {
        session_started_at: "session",
        revision: 1,
        state: "error",
        waiting_for: null,
      },
    };
    expect(currentReplyAttention("g", [request], [term]).get("first")).toEqual({
      errors: ["builder"],
    });
    expect(currentErrorDetail(term)).toBeUndefined();
    expect(
      currentReplyAttention("g", [request], [{ ...term, terminal_program_status: undefined }]).size,
    ).toBe(0);
    expect(
      currentErrorDetail({ ...error, effective_working_reason: "headless_turn_failed" }),
    ).toBeUndefined();
    expect(currentErrorDetail(error)).toBe("Rate limit exceeded");
  });
});
