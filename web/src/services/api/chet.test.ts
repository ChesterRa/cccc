import { afterEach, expect, it, vi } from "vite-plus/test";
import {
  chetSubmissionRefused,
  fetchChetHistory,
  fetchChetHistoryAfter,
  fetchChetInput,
  fetchChetStatus,
  isChetRecord,
  startChet,
  stopChet,
  submitChetInput,
} from "./chet";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function respond(body: unknown, status = 200) {
  vi.stubGlobal("window", { location: { search: "" } });
  return vi
    .spyOn(globalThis, "fetch")
    .mockResolvedValue(new Response(JSON.stringify(body), { status }));
}

const input = {
  kind: "input",
  id: "11111111-1111-4111-8111-111111111111",
  created_at: "2026-11-01T10:00:00.000000Z",
  request: { text: "hello", context: { group_id: "g1", group_title: "Design", scope_key: null } },
};

it("accepts each history fact only in the shape the host writes", () => {
  expect(isChetRecord(input)).toBe(true);
  expect(isChetRecord({ ...input, request: { text: "hello" } })).toBe(false);
  expect(
    isChetRecord({
      kind: "result",
      id: "r",
      created_at: "t",
      input_ids: ["a"],
      outcome: { status: "completed" },
    }),
  ).toBe(false);
  const transcript = {
    kind: "transcript",
    id: "t",
    created_at: "t",
    transcript: {
      call_id: "c",
      turn_id: "u",
      seq: 1,
      role: "user",
      text: "",
      final_update: true,
      complete: false,
    },
  };
  expect(isChetRecord(transcript)).toBe(true);
  // The order is required: without it a call's turns cannot be placed.
  for (const seq of [undefined, 0, 1.5]) {
    expect(isChetRecord({ ...transcript, transcript: { ...transcript.transcript, seq } })).toBe(
      false,
    );
  }
  expect(isChetRecord({ ...input, kind: "future_kind" })).toBe(false);
});

it("counts records it cannot show instead of dropping them silently", async () => {
  const fetch = respond({
    ok: true,
    result: {
      records: [input, { kind: "future_kind", id: "x", created_at: "t" }],
      before: "10",
      after: "99",
    },
  });
  const response = await fetchChetHistory({ limit: 50 });
  expect(new URL(String(fetch.mock.calls[0]![0]), "http://localhost").search).toBe("?limit=50");
  expect(response).toMatchObject({
    ok: true,
    result: { records: [input], skipped: 1, before: "10", after: "99", has_more: false },
  });
});

it("reads appended records after an opaque cursor", async () => {
  const fetch = respond({ ok: true, result: { records: [], after: "120", has_more: true } });
  const response = await fetchChetHistoryAfter("99/+");
  expect(
    new URL(String(fetch.mock.calls[0]![0]), "http://localhost").searchParams.get("after"),
  ).toBe("99/+");
  expect(response).toMatchObject({
    ok: true,
    result: { before: null, after: "120", has_more: true },
  });
});

it("reads a Group message's records and how its Group shows it, unreadable as unavailable", async () => {
  const groupInput = {
    kind: "group_input",
    id: "gi",
    created_at: "2026-11-01T10:00:00.000000Z",
    input: {
      group_id: "g1",
      group_generation: "gen",
      event_id: "e1",
      sender: { kind: "actor", actor_id: "peer-1" },
      reply_to: null,
    },
  };
  const dispatch = { kind: "group_dispatch", id: "gd", created_at: "t", input_id: "gi" };
  expect(isChetRecord(groupInput)).toBe(true);
  expect(isChetRecord(dispatch)).toBe(true);
  expect(
    isChetRecord({ ...groupInput, input: { ...groupInput.input, sender: { kind: "actor" } } }),
  ).toBe(false);
  const shown = {
    status: "available",
    group_title: "Design",
    sender_title: "Peer",
    text: "check this",
    sent_at: "2026-11-01T10:00:00Z",
    has_attachments: true,
    truncated: false,
    reply_event_id: "e2",
  };
  respond({
    ok: true,
    result: {
      records: [groupInput, dispatch],
      sources: { gi: shown, gone: { status: "unavailable" }, odd: { status: "available" } },
    },
  });
  expect(await fetchChetInput("gi")).toEqual({
    ok: true,
    result: {
      records: [groupInput, dispatch],
      sources: new Map<string, unknown>([
        ["gi", shown],
        ["gone", { status: "unavailable" }],
        ["odd", { status: "unavailable" }],
      ]),
    },
  });
});

it("reads an unknown ID as no records, and anything else malformed as an error", async () => {
  respond({ ok: true, result: { records: null } });
  expect(await fetchChetInput("missing")).toEqual({
    ok: true,
    result: { records: [], sources: new Map() },
  });
  respond({ ok: true, result: {} });
  expect((await fetchChetInput("missing")).ok).toBe(false);
});

it("rejects a malformed status rather than guessing live work", async () => {
  respond({ ok: true, result: { generation: "g", preparing: [], queued: "a", working: [] } });
  expect((await fetchChetStatus()).ok).toBe(false);
  respond({
    ok: true,
    result: {
      generation: null,
      preparing: ["a"],
      queued: [],
      working: [],
      history_write_failed: false,
      manually_stopped: false,
    },
  });
  expect(await fetchChetStatus()).toMatchObject({ ok: true, result: { owner_busy: false } });
  respond({
    ok: true,
    result: {
      generation: null,
      preparing: [],
      queued: [],
      working: [],
      history_write_failed: false,
      manually_stopped: false,
      start_problem: { code: "claude_workspace_untrusted", workspace: "/w" },
    },
  });
  expect(await fetchChetStatus()).toMatchObject({
    ok: true,
    result: { start_problem: { code: "claude_workspace_untrusted", workspace: "/w" } },
  });
  for (const code of [
    "hermes_setup_required",
    "antigravity_login_required",
    "qoder_login_required",
    "vibe_credentials_required",
    "copilot_login_required",
    "kimi_login_required",
    "kiro_login_required",
    "droid_login_required",
    "grok_login_required",
    "auggie_login_required",
    "omp_setup_required",
    "start_timeout",
    "runtime_retired",
    "start_failed",
  ] as const) {
    respond({
      ok: true,
      result: {
        generation: null,
        preparing: [],
        queued: [],
        working: [],
        history_write_failed: false,
        manually_stopped: false,
        start_problem: { code },
      },
    });
    expect(await fetchChetStatus()).toMatchObject({
      ok: true,
      result: { start_problem: { code } },
    });
  }
  respond({
    ok: true,
    result: {
      generation: null,
      preparing: [],
      queued: [],
      working: [],
      history_write_failed: false,
      manually_stopped: false,
      start_problem: { code: "future_start_code", workspace: "/w", detail: "secret" },
    },
  });
  expect(await fetchChetStatus()).toMatchObject({
    ok: true,
    result: { start_problem: { code: "start_failed" } },
  });
  for (const [sent, read] of [
    [{ code: "command_not_found", path: "/w/claude" }, { code: "command_not_found" }],
    [
      { code: "claude_outdated", installed: "2.1.200", required: "2.1.259", path: "/w/claude" },
      { code: "claude_outdated", installed: "2.1.200", required: "2.1.259" },
    ],
    [
      { code: "claude_outdated", installed: "unknown", required: "2.1.259" },
      { code: "start_failed" },
    ],
  ]) {
    respond({
      ok: true,
      result: {
        generation: null,
        preparing: [],
        queued: [],
        working: [],
        history_write_failed: false,
        manually_stopped: false,
        start_problem: sent,
      },
    });
    const status = await fetchChetStatus();
    expect(status.ok && status.result.start_problem).toEqual(read);
  }
  respond({
    ok: true,
    result: {
      generation: null,
      preparing: [],
      queued: [],
      working: [],
      history_write_failed: false,
      manually_stopped: false,
      start_problem: "raw error string",
    },
  });
  expect((await fetchChetStatus()).ok).toBe(false);
});

it("requires the stop flag, since a missing one would read as a running Chet", async () => {
  const stopped = {
    generation: "g",
    preparing: [],
    queued: [],
    working: [],
    history_write_failed: false,
    manually_stopped: true,
  };
  respond({ ok: true, result: stopped });
  expect(await fetchChetStatus()).toMatchObject({
    ok: true,
    result: { generation: "g", manually_stopped: true },
  });
  const { manually_stopped: _flag, ...unflagged } = stopped;
  respond({ ok: true, result: unflagged });
  expect((await fetchChetStatus()).ok).toBe(false);
  respond({ ok: true, result: { ...stopped, manually_stopped: "yes" } });
  expect((await fetchChetStatus()).ok).toBe(false);
});

it("reads how many Group messages wait for the next try, and shows nothing it can't read", async () => {
  const running = {
    generation: "g",
    preparing: [],
    queued: [],
    working: [],
    history_write_failed: false,
    manually_stopped: false,
  };
  const backoff = { waiting: 16, next_try_at: "2026-12-27T18:10:00Z" };
  for (const [sent, read] of [
    [backoff, backoff],
    [undefined, undefined],
    [null, undefined],
    [{ ...backoff, waiting: 0 }, undefined],
    [{ ...backoff, next_try_at: "soon" }, undefined],
    [{ waiting: 16 }, undefined],
  ]) {
    respond({ ok: true, result: { ...running, backoff: sent } });
    const status = await fetchChetStatus();
    expect(status.ok).toBe(true);
    expect(status.ok && status.result.backoff).toEqual(read);
  }
});

it("starts and stops Chet with a bodiless POST and reads the status it answers", async () => {
  const status = {
    generation: null,
    preparing: [],
    queued: [],
    working: [],
    history_write_failed: false,
    manually_stopped: true,
  };
  let fetch = respond({ ok: true, result: status });
  expect(await stopChet()).toMatchObject({ ok: true, result: { manually_stopped: true } });
  let [path, init] = fetch.mock.calls[0]!;
  expect(path).toBe("/api/v1/chet/stop");
  expect(init?.method).toBe("POST");
  expect(init?.body).toBeUndefined();
  fetch = respond({ ok: true, result: { ...status, generation: "g", manually_stopped: false } });
  expect(await startChet()).toMatchObject({ ok: true, result: { manually_stopped: false } });
  [path, init] = fetch.mock.calls.at(-1)!;
  expect(path).toBe("/api/v1/chet/start");
  expect(init?.method).toBe("POST");
  // A refusal keeps its code for the page to word.
  respond({ ok: false, error: { code: "chet_settings_unavailable", message: "unreadable" } }, 503);
  expect(await startChet()).toMatchObject({
    ok: false,
    error: { code: "chet_settings_unavailable" },
  });
});

it("posts the ID with the request and reads only the two registrations", async () => {
  const fetch = respond({ ok: true, result: { registration: "existing" } });
  const response = await submitChetInput("id-1", { text: "hi", context: null });
  const [path, init] = fetch.mock.calls[0]!;
  expect(path).toBe("/api/v1/chet/inputs");
  expect(JSON.parse(String(init?.body))).toEqual({
    id: "id-1",
    request: { text: "hi", context: null },
  });
  expect(response).toEqual({ ok: true, result: "existing" });
  respond({ ok: true, result: { registration: "maybe" } });
  expect((await submitChetInput("id-1", { text: "hi", context: null })).ok).toBe(false);
});

it("treats only refusals before registration as certainly not sent", () => {
  for (const code of [
    "invalid_request",
    "permission_denied",
    "read_only",
    "codex_voice_recovery_pending",
    "chet_stopped",
  ]) {
    expect(chetSubmissionRefused(code)).toBe(true);
  }
  // Other 400s and lost responses may follow a write.
  for (const code of [
    "chet_history_unknown",
    "chet_history_corrupt",
    "chet_submission_unknown",
    "NETWORK_ERROR",
    "HTTP_ERROR",
  ]) {
    expect(chetSubmissionRefused(code)).toBe(false);
  }
});

it("reads the new-session token only as a string and posts it only when asked", async () => {
  const status = {
    generation: null,
    preparing: [],
    queued: [],
    working: [],
    history_write_failed: false,
    start_problem: { code: "start_failed" },
    manually_stopped: false,
  };
  respond({ ok: true, result: { ...status, fresh_start_token: 7 } });
  const ignored = await fetchChetStatus();
  expect(ignored.ok && "fresh_start_token" in ignored.result).toBe(false);
  respond({ ok: true, result: { ...status, fresh_start_token: "tok" } });
  expect(await fetchChetStatus()).toMatchObject({ ok: true, result: { fresh_start_token: "tok" } });
  let fetch = respond({ ok: true, result: { ...status, generation: "g" } });
  await startChet("tok");
  expect(JSON.parse(String(fetch.mock.calls.at(-1)![1]?.body))).toEqual({ new_session_for: "tok" });
  // The ordinary start keeps retrying the earlier session.
  fetch = respond({ ok: true, result: { ...status, generation: "g" } });
  await startChet();
  expect(fetch.mock.calls.at(-1)![1]?.body).toBeUndefined();
});
