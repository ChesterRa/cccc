import { expect, it } from "vite-plus/test";
import i18n, { i18nReady } from "../i18n";
import type { Actor, ChatMessageData, LedgerEvent } from "../types";
import { isBrowserWebModelRuntime } from "../types";
import {
  browserGroupRecipientIds,
  buildWebModelDeliveryStatusByEventId,
  chatWebModelDeliveryStatuses,
  latestWebModelDeliveryStatusNeedingAppPermissionHint,
  newerWebModelDeliveryStatus,
  WEB_MODEL_DELIVERY_EVIDENCE_CODES,
  webModelDeliveryDetailText,
  type WebModelDeliveryStatus,
} from "./webModelDeliveryStatus";

// A Group visitor or an exhibit gets only the evidence code, so each one needs a sentence.
it.each(["en", "zh", "ja"])("explains every recognized evidence code in %s", async (lng) => {
  await i18nReady;
  try {
    await i18n.changeLanguage(lng);
    await i18n.loadNamespaces("chat");
    const t = i18n.getFixedT(lng);
    const sentences = new Set<string>();
    for (const code of WEB_MODEL_DELIVERY_EVIDENCE_CODES) {
      const text = webModelDeliveryDetailText(t, ` ${code} `);
      expect(text, code).not.toContain(code);
      expect(text, code).not.toBe("");
      sentences.add(text);
    }
    expect(sentences.size).toBe(WEB_MODEL_DELIVERY_EVIDENCE_CODES.size);
    // Diagnostic text is never parsed for a code.
    expect(webModelDeliveryDetailText(t, "composer_occupied: draft seen")).toBe(
      "composer_occupied: draft seen",
    );
    expect(webModelDeliveryDetailText(t, "")).toBe("");
  } finally {
    await i18n.changeLanguage("en");
  }
});

it("keeps browser recovery and permission notices on current browser Actors", () => {
  const events = ["chatgpt", "grok", "removed"].map((actor) => ({
    id: actor + "-receipt",
    ts: new Date().toISOString(),
    kind: "web_model.browser_delivery.ambiguous",
    data: { actor_id: actor, delivery_id: actor + "-batch", event_ids: [actor + "-message"] },
  })) as LedgerEvent[];
  const actors = [
    { id: "chatgpt", runtime: "web_model" },
    { id: "grok", runtime: "grok_web_model" },
  ];
  const ids = new Set(
    actors.filter((actor) => isBrowserWebModelRuntime(actor.runtime)).map((actor) => actor.id),
  );
  const statuses = buildWebModelDeliveryStatusByEventId(events, ids);
  expect(Object.keys(statuses)).toEqual(["chatgpt-message"]);
  expect(latestWebModelDeliveryStatusNeedingAppPermissionHint(statuses)?.actorId).toBe("chatgpt");
  expect(buildWebModelDeliveryStatusByEventId(events, new Set())).toEqual({});
  // Projection never deletes or rewrites the historical receipts.
  expect(events).toHaveLength(3);
});

it("applies the same Actor boundary to hydrated message receipts", () => {
  const event = {
    id: "grok-message",
    kind: "chat.message",
    _web_model_delivery_status: {
      state: "ambiguous",
      actor_id: "grok",
      delivery_id: "old-browser-batch",
      updated_at: new Date().toISOString(),
    },
  } as LedgerEvent;
  const statuses = buildWebModelDeliveryStatusByEventId([event], new Set(["chatgpt"]));
  expect(statuses).toEqual({});
  expect(latestWebModelDeliveryStatusNeedingAppPermissionHint(statuses)).toBeNull();
});

const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

function receipt(
  actor: string,
  state: string,
  minutes: number,
  data: Record<string, unknown> = {},
): LedgerEvent {
  return {
    id: `${actor}-${state}-${minutes}`,
    ts: minutesAgo(minutes),
    kind: `web_model.browser_delivery.${state}`,
    data: {
      actor_id: actor,
      delivery_id: `${actor}-${minutes}`,
      event_ids: [`${actor}-message-${minutes}`],
      ...data,
    },
  } as LedgerEvent;
}

const HELD_BY_DRAFT = {
  error:
    "The conversation has a different unsent draft; CCCC preserved it without sending this batch.",
  submission_evidence: "composer_occupied",
};

it("keeps the permission notice away from an Actor whose latest batch a draft held back", () => {
  const actors = new Set(["chatgpt", "other"]);
  const notice = (events: LedgerEvent[]) =>
    latestWebModelDeliveryStatusNeedingAppPermissionHint(
      buildWebModelDeliveryStatusByEventId(events, actors),
    );
  const submitted = receipt("chatgpt", "submitted", 5, { submission_evidence: "message_echo" });
  const held = receipt("chatgpt", "ambiguous", 1, HELD_BY_DRAFT);
  // The earlier submitted batch must not bring the notice back.
  expect(notice([submitted, held])).toBeNull();
  // Another Actor's notice stays.
  expect(notice([receipt("other", "submitted", 10), submitted, held])?.actorId).toBe("other");
  // A later batch of the same Actor that was submitted shows it again.
  expect(
    notice([receipt("chatgpt", "ambiguous", 5, HELD_BY_DRAFT), receipt("chatgpt", "submitted", 1)])
      ?.state,
  ).toBe("submitted");
  // Other unverified batches keep the notice.
  expect(
    notice([
      receipt("chatgpt", "ambiguous", 1, {
        error: "browser model remained unavailable after the bounded automatic retry budget",
        submission_evidence: "deferred_retry_budget_exhausted",
      }),
    ])?.evidence,
  ).toBe("deferred_retry_budget_exhausted");
  // A held-back record dated in the future does not hide a current notice.
  expect(notice([submitted, receipt("chatgpt", "ambiguous", -5, HELD_BY_DRAFT)])?.state).toBe(
    "submitted",
  );
});

it("keeps the readable reason in the tooltip and the evidence apart", () => {
  const statuses = buildWebModelDeliveryStatusByEventId(
    [
      receipt("chatgpt", "ambiguous", 2, HELD_BY_DRAFT),
      receipt("chatgpt", "submitted", 1, {
        submission_evidence: "message_echo",
        commit_error: "completion is still pending",
      }),
    ],
    new Set(["chatgpt"]),
  );
  expect(statuses["chatgpt-message-2"]).toMatchObject({
    detail: HELD_BY_DRAFT.error,
    evidence: "composer_occupied",
  });
  expect(statuses["chatgpt-message-1"]).toMatchObject({
    detail: "message_echo",
    evidence: "message_echo",
  });
});

it("keeps the browser evidence that a hydrated message receipt carries", () => {
  const event = {
    id: "chatgpt-message",
    kind: "chat.message",
    _web_model_delivery_status: {
      state: "ambiguous",
      actor_id: "chatgpt",
      delivery_id: "chatgpt-batch",
      updated_at: minutesAgo(1),
      detail: HELD_BY_DRAFT.error,
      submission_evidence: "composer_occupied",
    },
  } as LedgerEvent;
  const statuses = buildWebModelDeliveryStatusByEventId([event], new Set(["chatgpt"]));
  expect(statuses["chatgpt-message"]).toMatchObject({
    detail: HELD_BY_DRAFT.error,
    evidence: "composer_occupied",
  });
  // A batch that a draft held back brings no app-permission notice after a reload either.
  expect(latestWebModelDeliveryStatusNeedingAppPermissionHint(statuses)).toBeNull();
});

it("lets the newer delivery record win in whatever order a window lists them", () => {
  const actors = new Set(["chatgpt"]);
  // The daemon writes six fractional digits; these two fall within one millisecond.
  const newer = "2026-12-07T03:00:00.123456Z";
  const older = "2026-12-07T03:00:00.123450Z";
  const hydrated = (state: string, updatedAt: string) =>
    ({
      id: "chatgpt-message",
      kind: "chat.message",
      _web_model_delivery_status: {
        state,
        actor_id: "chatgpt",
        delivery_id: `batch-${state}`,
        updated_at: updatedAt,
      },
    }) as LedgerEvent;
  const raw = (state: string, ts: string) =>
    ({
      id: `receipt-${state}`,
      ts,
      kind: `web_model.browser_delivery.${state}`,
      data: { actor_id: "chatgpt", delivery_id: `batch-${state}`, event_ids: ["chatgpt-message"] },
    }) as LedgerEvent;
  const state = (events: LedgerEvent[]) =>
    buildWebModelDeliveryStatusByEventId(events, actors)["chatgpt-message"]?.state;
  expect(state([hydrated("submitted", newer), raw("ambiguous", older)])).toBe("submitted");
  expect(state([raw("ambiguous", older), hydrated("submitted", newer)])).toBe("submitted");
  expect(state([hydrated("ambiguous", older), raw("submitted", newer)])).toBe("submitted");
  expect(state([raw("submitted", newer), hydrated("ambiguous", older)])).toBe("submitted");
  expect(state([raw("submitted", newer), raw("ambiguous", older)])).toBe("submitted");
});

it("shows the status a sender's older message carries without letting the filter move the notice", () => {
  const actors = new Set(["chatgpt"]);
  const stored = (id: string, actor: string, state: string, updatedAt: string) =>
    ({
      id,
      kind: "chat.message",
      _web_model_delivery_status: {
        state,
        actor_id: actor,
        delivery_id: `${id}-${actor}`,
        updated_at: updatedAt,
      },
    }) as LedgerEvent;
  // Only a sender filter read this older message; the live conversation does not hold it.
  const filtered = stored("older-message", "chatgpt", "submitted", minutesAgo(1));
  const statuses = chatWebModelDeliveryStatuses([], [filtered], actors);
  expect(statuses.rows["older-message"]).toMatchObject({ state: "submitted", actorId: "chatgpt" });
  expect(statuses.live).toEqual({});
  // The same status would bring the notice if the notice read the filtered rows.
  expect(latestWebModelDeliveryStatusNeedingAppPermissionHint(statuses.rows)?.actorId).toBe(
    "chatgpt",
  );
  expect(latestWebModelDeliveryStatusNeedingAppPermissionHint(statuses.live)).toBeNull();
  // An older status stored on a filtered row does not hide a newer record of the conversation.
  const live = receipt("chatgpt", "ambiguous", 0);
  const row = stored("chatgpt-message-0", "chatgpt", "submitted", minutesAgo(5));
  expect(chatWebModelDeliveryStatuses([live], [row], actors).rows["chatgpt-message-0"]?.state).toBe(
    "ambiguous",
  );
  // The newer record wins before the member check: a newer record of a member that no longer
  // delivers through the browser leaves no status, rather than bringing back an older one.
  const switched = receipt("grok", "submitted", 0, { event_ids: ["shared-message"] });
  const older = stored("shared-message", "chatgpt", "ambiguous", minutesAgo(5));
  expect(chatWebModelDeliveryStatuses([switched], [older], actors).rows).toEqual({});
});

it("keeps a released batch closed for recovery until the batch is confirmed", () => {
  const actors = new Set(["chatgpt"]);
  const at = minutesAgo(1);
  const later = minutesAgo(0);
  const projected = {
    state: "ambiguous",
    actor_id: "chatgpt",
    delivery_id: "batch-a",
    updated_at: at,
    recovery_closed: true,
  } as const;
  const hydrated = { id: "message-a", kind: "chat.message", _web_model_delivery_status: projected };
  const raw = (state: string, ts: string) =>
    ({
      id: `receipt-${state}`,
      ts,
      kind: `web_model.browser_delivery.${state}`,
      data: { actor_id: "chatgpt", delivery_id: "batch-a", event_ids: ["message-a"] },
    }) as LedgerEvent;
  const closed = (events: LedgerEvent[]) =>
    buildWebModelDeliveryStatusByEventId(events, actors)["message-a"];
  // The daemon's marker survives the same record arriving raw afterwards, in either order.
  expect(closed([hydrated as LedgerEvent])).toMatchObject({ recoveryClosed: true });
  expect(closed([hydrated as LedgerEvent, raw("ambiguous", at)])).toMatchObject({
    state: "ambiguous",
    recoveryClosed: true,
  });
  expect(closed([raw("ambiguous", at), hydrated as LedgerEvent])?.recoveryClosed).toBe(true);
  // A released batch brings no app permission notice.
  expect(
    latestWebModelDeliveryStatusNeedingAppPermissionHint({
      "message-a": closed([hydrated as LedgerEvent])!,
    }),
  ).toBeNull();
  // A later confirmed state of the batch carries no marker, so it brings the notice as usual.
  const confirmed = closed([hydrated as LedgerEvent, raw("submitted", later)]);
  expect(confirmed).toMatchObject({ state: "submitted" });
  expect(confirmed?.recoveryClosed).toBeFalsy();
  expect(
    latestWebModelDeliveryStatusNeedingAppPermissionHint({ "message-a": confirmed! }),
  ).not.toBeNull();
  // The same rules hold where a reload or a status response meets the row already shown.
  const unmarked = { ...projected, recovery_closed: undefined };
  expect(newerWebModelDeliveryStatus(unmarked, projected)?.recovery_closed).toBe(true);
  expect(newerWebModelDeliveryStatus(projected, unmarked)?.recovery_closed).toBe(true);
  const submitted = { ...unmarked, state: "submitted", updated_at: later } as const;
  expect(newerWebModelDeliveryStatus(submitted, projected)?.recovery_closed).toBeUndefined();
  // Another batch of the member is not closed by this one's marker.
  const other = { ...unmarked, delivery_id: "batch-b", updated_at: later };
  expect(newerWebModelDeliveryStatus(other, projected)?.recovery_closed).toBeUndefined();
});

it("keeps a draft-held batch quiet after its release", () => {
  const earlier: WebModelDeliveryStatus = {
    state: "submitted",
    actorId: "chatgpt",
    deliveryId: "batch-1",
    updatedAt: minutesAgo(3),
    detail: "",
  };
  const released: WebModelDeliveryStatus = {
    state: "ambiguous",
    actorId: "chatgpt",
    deliveryId: "batch-2",
    updatedAt: minutesAgo(1),
    detail: "",
    evidence: "composer_occupied",
    recoveryClosed: true,
  };
  // The released batch is still the Actor's latest, so the draft keeps the earlier batch quiet.
  expect(latestWebModelDeliveryStatusNeedingAppPermissionHint({ earlier, released })).toBeNull();
  // A released batch that no draft held brings no notice itself; the earlier batch still may.
  const interrupted = { ...released, evidence: "interrupted_dispatch" };
  expect(
    latestWebModelDeliveryStatusNeedingAppPermissionHint({ earlier, released: interrupted })
      ?.deliveryId,
  ).toBe("batch-1");
});

it("follows the browser members of the user's forward, not of a transported copy", () => {
  const status = { replied: false, reply_requested: false, cancelled: false, delivery_state: "" };
  const actors: Actor[] = ["one", "two"].map((id) => ({ id, runtime: "web_model" }));
  const members = (by: string, data: Partial<ChatMessageData>) =>
    browserGroupRecipientIds(
      {
        id: "forward",
        kind: "chat.message",
        group_id: "g_here",
        by,
        data: { text: "Check", to: ["one", "two"], src_event_id: "original", ...data },
        _obligation_status: { one: status, two: status },
      },
      actors,
    );
  expect(members("user", { src_group_id: "g_here" })).toEqual(["one", "two"]);
  expect(members("user", { src_group_id: "g_other" })).toEqual(["one", "two"]);
  expect(members("g_other::user", { src_group_id: "g_other" })).toEqual([]);
  const earlier = { src_group_id: "g_other", client_id: "cross_group:original:g_here" };
  expect(members("user", earlier)).toEqual([]);
  expect(members("connect:i-far", { src_group_id: "g_far", src_instance_id: "i-far" })).toEqual([]);
});
