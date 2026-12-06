import { expect, it } from "vite-plus/test";
import type { LedgerEvent } from "../types";
import { isBrowserWebModelRuntime } from "../types";
import {
  buildWebModelDeliveryStatusByEventId,
  latestWebModelDeliveryStatusNeedingAppPermissionHint,
} from "./webModelDeliveryStatus";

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
