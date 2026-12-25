import { describe, expect, it } from "vite-plus/test";
import type { Actor, LedgerEvent } from "../types";
import {
  currentErrorDetail,
  currentRecipientErrors,
  currentReplyErrors,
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
    expect(currentReplyErrors("g", [request, second], members)).toEqual(
      new Map([["second", ["builder"]]]),
    );
    expect(
      currentReplyErrors("g", [request, second, cancelled], [error, { ...error, id: "reviewer" }])
        .size,
    ).toBe(0);
    expect(currentRecipientErrors("g", request, members)).toEqual([error]);
    expect(currentRecipientErrors("g", cancelled, members)).toEqual([]);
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
      ["ordinary", ["builder"]],
      ["first", ["reviewer"]],
    ]);
    expect(currentReplyErrors("g", events, members)).toEqual(expected);
    expect(currentRecipientErrors("g", sent, members)).toEqual([error]);
    for (const change of [
      { _streaming: true },
      { kind: "runtime.delivery" },
      { data: { pending_placeholder: true, text: "..." } },
      { data: { message_mode: "mail", text: "draft" } },
      { group_id: "elsewhere" },
    ]) {
      expect(currentReplyErrors("g", [...events, { ...answer, ...change }], members)).toEqual(
        expected,
      );
    }
    expect(currentReplyErrors("g", [...events, answer], members)).toEqual(
      new Map([["first", ["reviewer"]]]),
    );
    expect(currentReplyErrors("g", [request, answer], [error]).get("first")).toEqual(["builder"]);
  });
  it("never borrows a local error for a remote request, another sender or a replacement member", () => {
    for (const change of [
      { dst_group_id: "g2" },
      { dst_instance_id: "i2" },
      { src_instance_id: "i3" },
      { client_id: "cross_group:2" },
      { message_mode: "mail" },
    ]) {
      expect(
        currentReplyErrors("g", [{ ...request, data: { ...request.data, ...change } }], [error])
          .size,
      ).toBe(0);
    }
    for (const change of [
      { group_id: "g2" },
      { by: "peer" },
      { ts: undefined },
      { ts: error.created_at },
    ]) {
      expect(currentReplyErrors("g", [{ ...request, ...change }], [error]).size).toBe(0);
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
      expect(currentReplyErrors("g", [request], [{ ...error, ...change }]).size).toBe(0);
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
    expect(currentReplyErrors("g", [request], [term]).get("first")).toEqual(["builder"]);
    expect(currentErrorDetail(term)).toBeUndefined();
    expect(
      currentReplyErrors("g", [request], [{ ...term, terminal_program_status: undefined }]).size,
    ).toBe(0);
    expect(
      currentErrorDetail({ ...error, effective_working_reason: "headless_turn_failed" }),
    ).toBeUndefined();
    expect(currentErrorDetail(error)).toBe("Rate limit exceeded");
  });
});
