import { describe, expect, it } from "vite-plus/test";
import type { LedgerEvent } from "../types";
import {
  buildChatBucketPatch,
  EMPTY_CHAT_BUCKET,
  type GroupChatBucket,
  type GroupStateSnapshot,
} from "./groupStoreCore";
import {
  completeStreamingEventsForActorPatch,
  promoteStreamingEventToStreamPatch,
  promoteStreamingEventsByPrefixPatch,
  reconcileStreamingMessagePatch,
  removeStreamingEventPatch,
  type StreamingChatBucketPatch,
  upsertStreamingActivityPatch,
  upsertStreamingEventPatch,
} from "./groupStreamingReducers";

function apply(bucket: GroupChatBucket, patch: StreamingChatBucketPatch | null): GroupChatBucket {
  expect(patch).not.toBeNull();
  const snapshot: GroupStateSnapshot = {
    groups: [],
    selectedGroupId: "g",
    chatByGroup: { g: bucket },
    groupDoc: null,
    actors: [],
    groupContext: null,
    groupSettings: null,
    groupPresentation: null,
  };
  return buildChatBucketPatch(snapshot, "g", patch!)!.chatByGroup!.g;
}

function answer(bucket: GroupChatBucket, actorId: string, text: string): GroupChatBucket {
  return apply(
    bucket,
    reconcileStreamingMessagePatch(bucket, "g", actorId, {
      pendingEventId: "source",
      streamId: `${actorId}-stream`,
      ts: "2026-12-19T00:00:01Z",
      fullText: text,
      eventText: text,
      activities: [],
      completed: false,
      transientStream: false,
    }),
  );
}

function localPlaceholder(actorId: string): LedgerEvent {
  return {
    id: `local:L:${actorId}`,
    ts: "2026-12-19T00:00:00Z",
    kind: "chat.message",
    group_id: "g",
    by: actorId,
    _streaming: true,
    data: {
      text: "",
      stream_id: `local:L:${actorId}`,
      pending_event_id: "L",
      pending_placeholder: true,
    },
  };
}

describe("reply sessions for one source with several recipients", () => {
  it("keeps each member's text, phase and stream", () => {
    let bucket = answer({ ...EMPTY_CHAT_BUCKET }, "ds1", "Papaya-314");
    bucket = answer(bucket, "ds2", "Radish-926");
    const blocks = (actorId: string) =>
      bucket.previewSessionsByActorId[actorId].flatMap((session) =>
        session.transcriptBlocks.map((block) => block.text),
      );
    expect(blocks("ds1")).toEqual(["Papaya-314"]);
    expect(blocks("ds2")).toEqual(["Radish-926"]);

    bucket = apply(bucket, completeStreamingEventsForActorPatch(bucket, "ds1"));
    expect(bucket.latestActorPreviewByActorId.ds1).toMatchObject({
      phase: "completed",
      currentStreamId: "ds1-stream",
    });
    expect(bucket.latestActorPreviewByActorId.ds2).toMatchObject({
      phase: "streaming",
      currentStreamId: "ds2-stream",
      latestText: "Radish-926",
    });
  });

  it("moves every member's local placeholder to the posted message", () => {
    let bucket = { ...EMPTY_CHAT_BUCKET };
    for (const actorId of ["c1", "c2"]) {
      bucket = apply(bucket, upsertStreamingEventPatch(bucket, "g", localPlaceholder(actorId)));
    }
    bucket = apply(bucket, promoteStreamingEventsByPrefixPatch(bucket, "local:L:", "E"));
    expect(Object.keys(bucket.replySessionsByKey).sort()).toEqual(["c1:E", "c2:E"]);
    expect(bucket.replySessionsByKey["c1:E"].currentStreamId).toBe("pending:E:c1");
    expect(bucket.replySessionsByKey["c2:E"].currentStreamId).toBe("pending:E:c2");
    expect(bucket.replySessionKeyByStreamId).toEqual({
      "pending:E:c1": "c1:E",
      "pending:E:c2": "c2:E",
    });
  });

  it("leaves no session behind when a stream takes over a local placeholder early", () => {
    let bucket = { ...EMPTY_CHAT_BUCKET };
    bucket = apply(bucket, upsertStreamingEventPatch(bucket, "g", localPlaceholder("c1")));
    // The stream arrives before the posted message ID replaces the local one.
    bucket = apply(bucket, promoteStreamingEventToStreamPatch(bucket, "c1", "E", "real"));
    expect(Object.keys(bucket.replySessionsByKey)).toEqual(["c1:E"]);
    bucket = apply(bucket, removeStreamingEventPatch(bucket, "real"));
    expect(bucket.replySessionsByKey).toEqual({});
    expect(bucket.replySessionKeyByStreamId).toEqual({});
  });

  it("drops the pending stream when activity brings the real stream", () => {
    const activity = (id: string) => ({
      id,
      kind: "thinking",
      status: "started",
      summary: id,
      ts: "2026-12-19T00:00:01Z",
    });
    let bucket = { ...EMPTY_CHAT_BUCKET };
    bucket = apply(
      bucket,
      upsertStreamingActivityPatch(bucket, "g", "a", { pendingEventId: "E" }, activity("one")),
    );
    bucket = apply(
      bucket,
      upsertStreamingActivityPatch(
        bucket,
        "g",
        "a",
        { pendingEventId: "E", streamId: "real" },
        activity("two"),
      ),
    );
    expect(bucket.replySessionKeyByStreamId).toEqual({ real: "a:E" });
    expect(Object.keys(bucket.streamingActivitiesByStreamId)).toEqual(["real"]);
    bucket = apply(bucket, removeStreamingEventPatch(bucket, "real"));
    expect(bucket.replySessionsByKey).toEqual({});
    expect(bucket.replySessionKeyByStreamId).toEqual({});
  });
});
