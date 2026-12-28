// @vitest-environment happy-dom
import { useUIStore } from "../../stores/useUIStore";
import { useGroupStore } from "../../stores/useGroupStore";
import {
  getGroupChatBucket,
  groupViewCache,
  internalActorsRequestEpochByGroup,
  refreshActorsInFlight,
  refreshActorsQueued,
  saveGroupView,
} from "../../stores/groupStoreCore";
import * as api from "../../services/api";
import { clearActorsReadOnlyRequest } from "../../services/api/base";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import type { Actor, ChatMessageData, LedgerEvent } from "../../types";
import { processLedgerEvent, type LedgerEventProcessorDeps } from "./ledgerEventProcessor";

function processorDeps() {
  const appendEvent = vi.fn();
  const updateReadStatus = vi.fn();
  const updateObligationStatus = vi.fn();
  const updateActorActivity = vi.fn();
  const refreshActors = vi.fn();
  const showError = vi.fn();
  const noop = vi.fn();
  const deps = {
    actors: [],
    activeTab: "chat",
    chatAtBottom: true,
    onContextSync: noop,
    onGroupScopeChanged: noop,
    appendEvent,
    updateReadStatus,
    updateObligationStatus,
    incrementActorUnread: noop,
    incrementWebModelQueued: noop,
    updateActorActivity,
    updateGroupRuntimeState: noop,
    promoteStreamingEventsByPrefix: noop,
    removeStreamingEvent: noop,
    clearEmptyStreamingEventsForActor: noop,
    refreshActors,
    refreshPresentation: noop,
    incrementChatUnread: noop,
    showError,
    markPresentationSlotAttention: noop,
    clearPresentationSlotAttention: noop,
  } as unknown as LedgerEventProcessorDeps;
  return {
    deps,
    appendEvent,
    updateReadStatus,
    updateObligationStatus,
    updateActorActivity,
    refreshActors,
    showError,
  };
}

describe("processLedgerEvent actor activity", () => {
  it("fetches the live confirmation flag once when a handoff wakes a managed member", () => {
    const groupId = "g_confirmation";
    const { deps, refreshActors } = processorDeps();
    const stopped: Actor = { id: "reviewer", runtime: "claude", running: false };
    const waiting: Actor = {
      ...stopped,
      running: true,
      effective_working_state: "waiting",
      effective_working_reason: "managed_agent_session_pending",
    };
    const event = { kind: "actor.activity", data: { actors: [waiting] } } as LedgerEvent;
    useGroupStore.setState({ selectedGroupId: groupId, actors: [stopped] });
    processLedgerEvent("other", event, deps);
    expect(refreshActors).not.toHaveBeenCalled();
    processLedgerEvent(groupId, event, deps);
    expect(refreshActors).toHaveBeenCalledWith(groupId, { includeUnread: false });
    useGroupStore.setState({ actors: [waiting] });
    processLedgerEvent(groupId, event, deps);
    expect(refreshActors).toHaveBeenCalledTimes(1);
  });

  it("keeps the source group id on actor activity updates", () => {
    const { deps, updateActorActivity } = processorDeps();
    const actors = [{ id: "peer1", running: false }];

    processLedgerEvent(
      "g_previous",
      { kind: "actor.activity", data: { actors } } as LedgerEvent,
      deps,
    );

    expect(updateActorActivity).toHaveBeenCalledWith(actors, "g_previous");
  });

  it("keeps a terminal report out of Group lifecycle and refreshes an unobserved PTY", () => {
    const groupId = "g_report";
    const { deps, updateActorActivity, refreshActors } = processorDeps();
    const actor: Actor = {
      id: "reporting",
      running: true,
      effective_working_state: "waiting",
      effective_working_reason: "pty_running_state_unknown",
      terminal_program_status: {
        session_started_at: "2026-09-08T09:00:00.000001Z",
        revision: 1,
        state: "idle",
        waiting_for: null,
      },
    };
    const event = {
      kind: "actor.activity",
      data: { actors: [actor], terminal_program_only: true },
    } as LedgerEvent;
    useGroupStore.setState({
      selectedGroupId: groupId,
      actors: [actor],
      groups: [
        {
          group_id: groupId,
          title: "Fixture",
          topic: "",
          state: "idle",
          runtime_status: { lifecycle_state: "idle", runtime_running: true },
        },
      ],
    });
    processLedgerEvent(groupId, event, deps);
    expect(updateActorActivity).toHaveBeenCalledWith([actor], groupId, true);
    expect(deps.updateGroupRuntimeState).not.toHaveBeenCalled();
    expect(refreshActors).not.toHaveBeenCalled();
    useGroupStore.setState({ actors: [{ ...actor, terminal_program_status: undefined }] });
    processLedgerEvent(groupId, event, deps);
    expect(refreshActors).toHaveBeenCalledWith(groupId, { includeUnread: false });
  });
});

describe("processLedgerEvent refused starts", () => {
  it("reloads members when an automatic start was refused for a changed setting", () => {
    const { deps, refreshActors } = processorDeps();
    const delivery = (reason_code: string) =>
      ({
        kind: "runtime.delivery",
        data: {
          actor_id: "peer",
          source_event_id: "e1",
          state: "failed",
          reason_code,
          retryable: true,
        },
      }) as unknown as LedgerEvent;
    processLedgerEvent("g_refused", delivery("agent_not_running"), deps);
    expect(refreshActors).not.toHaveBeenCalled();
    processLedgerEvent("g_refused", delivery("resume_workspace"), deps);
    expect(refreshActors).toHaveBeenCalledWith("g_refused", { includeUnread: false });
    useGroupStore.setState({
      selectedGroupId: "g_refused",
      actors: [{ id: "peer", runtime_session_refused_reason: "resume_workspace" } as Actor],
    });
    processLedgerEvent("g_refused", delivery("resume_workspace"), deps);
    expect(refreshActors).toHaveBeenCalledTimes(1);
    processLedgerEvent("g_refused", delivery("resume_storage"), deps);
    expect(refreshActors).toHaveBeenCalledTimes(2);
    // A conversation that could not be reopened is read the same way.
    processLedgerEvent("g_refused", delivery("resume_paused"), deps);
    expect(refreshActors).toHaveBeenCalledTimes(3);
    const failed = { id: "peer", running: false, runtime_session_status: "resume_failed" };
    const refused = { ...failed, runtime_session_refused_reason: "resume_settings" };
    // The settings can be put back outside CCCC: a refusal still shown here is read once more.
    useGroupStore.setState({ actors: [refused as Actor] });
    processLedgerEvent("g_refused", delivery("resume_paused"), deps);
    expect(refreshActors).toHaveBeenCalledTimes(4);
    useGroupStore.setState({ actors: [failed as Actor] });
    processLedgerEvent("g_refused", delivery("resume_paused"), deps);
    expect(refreshActors).toHaveBeenCalledTimes(4);
  });
});

describe("processLedgerEvent obligation facts", () => {
  function connectReplyFixture() {
    useGroupStore.setState({ chatByGroup: {} });
    const source = { instance_id: "A", device_id: "device-a", group_id: "g1" };
    const target = { instance_id: "B", device_id: "device-b", group_id: "g2" };
    const sender = { id: "worker", generation: "worker-1" };
    const request = {
      id: "request-1",
      kind: "chat.message",
      group_id: "g1",
      by: "user",
      data: {
        text: "Please reply",
        message_mode: "request_reply",
        dst_instance_id: "B",
        dst_group_id: "g2",
        connect_message: { source, target, recipients: [sender], delivery_id: "delivery-1" },
      },
      _obligation_status: {
        worker: { replied: false, cancelled: false, reply_requested: true, delivery_state: "" },
      },
    } as LedgerEvent;
    const reply = {
      id: "reply-1",
      kind: "chat.message",
      group_id: "g1",
      by: "connect:B",
      data: {
        text: "Done",
        message_mode: "send",
        reply_to: request.id,
        src_instance_id: "B",
        src_group_id: "g2",
        connect_message: {
          source: target,
          target: source,
          sender,
          reply_to: { event_id: request.id, delivery_id: "delivery-1" },
        },
      },
    } as LedgerEvent;
    const { deps } = processorDeps();
    deps.appendEvent = useGroupStore.getState().appendEvent;
    deps.updateObligationStatus = useGroupStore.getState().updateObligationStatus;
    useGroupStore.getState().setEvents([request], "g1");
    return { request, reply, deps };
  }

  it("projects a qualified remote reply immediately without reloading message statuses", () => {
    const { reply, deps } = connectReplyFixture();
    processLedgerEvent("g1", reply, deps);
    const request = useGroupStore
      .getState()
      .chatByGroup.g1.events.find((e) => e.id === "request-1");
    expect(request?._obligation_status?.worker.replied).toBe(true);
    processLedgerEvent("g1", reply, deps);
    expect(
      useGroupStore.getState().chatByGroup.g1.events.filter((e) => e.id === "reply-1"),
    ).toHaveLength(1);
  });

  it("updates a remote request retained only in the open history window", () => {
    const { request, reply, deps } = connectReplyFixture();
    const state = useGroupStore.getState();
    useGroupStore.setState({
      chatByGroup: {
        ...state.chatByGroup,
        g1: {
          ...state.chatByGroup.g1,
          events: [],
          chatWindow: {
            groupId: "g1",
            centerEventId: request.id!,
            centerIndex: 0,
            events: [request],
            hasMoreBefore: false,
            hasMoreAfter: false,
          },
        },
      },
    });
    processLedgerEvent("g1", reply, deps);
    expect(
      useGroupStore.getState().chatByGroup.g1.chatWindow?.events[0]._obligation_status?.worker
        .replied,
    ).toBe(true);
  });

  it("preserves a cancellation that preceded the remote reply", () => {
    const { reply, deps } = connectReplyFixture();
    deps.updateObligationStatus("request-1", { cancelled: true }, "g1");
    processLedgerEvent("g1", reply, deps);
    expect(
      useGroupStore.getState().chatByGroup.g1.events.find((e) => e.id === "request-1")
        ?._obligation_status?.worker,
    ).toMatchObject({ replied: false, cancelled: true });
  });

  it("still fulfills a local recipient's obligation for an inbound Connect request", () => {
    const { request, reply, deps } = connectReplyFixture();
    delete (request.data as ChatMessageData).dst_instance_id;
    delete (request.data as ChatMessageData).dst_group_id;
    request.by = "connect:B";
    reply.by = "worker";
    delete (reply.data as ChatMessageData).connect_message;
    useGroupStore.getState().setEvents([request], "g1");
    processLedgerEvent("g1", reply, deps);
    expect(
      useGroupStore.getState().chatByGroup.g1.events.find((e) => e.id === "request-1")
        ?._obligation_status?.worker.replied,
    ).toBe(true);
  });

  it.each(["local", "instance", "group", "device", "actor", "generation", "reference", "missing"])(
    "does not fulfill a remote obligation with a mismatched %s identity",
    (mismatch) => {
      const { reply, deps } = connectReplyFixture();
      const data = reply.data as ChatMessageData;
      const remote = structuredClone(data.connect_message!);
      data.connect_message = remote;
      if (mismatch === "local") {
        reply.by = "worker";
        delete data.connect_message;
      }
      if (mismatch === "instance") {
        remote.source.instance_id = "C";
        reply.by = "connect:C";
      }
      if (mismatch === "group") remote.source.group_id = "other";
      if (mismatch === "device") remote.source.device_id = "replacement";
      if (mismatch === "actor") remote.sender.id = "other";
      if (mismatch === "generation") remote.sender.generation = "worker-2";
      if (mismatch === "reference") remote.reply_to!.delivery_id = "other";
      if (mismatch === "missing") delete data.connect_message;
      processLedgerEvent("g1", reply, deps);
      const request = useGroupStore
        .getState()
        .chatByGroup.g1.events.find((e) => e.id === "request-1");
      expect(request?._obligation_status?.worker.replied).toBe(false);
    },
  );
  it("refreshes authoritative unread counts after a Mail read fact", () => {
    const { deps, appendEvent, updateReadStatus, refreshActors } = processorDeps();
    processLedgerEvent(
      "g1",
      { kind: "mail.read", data: { actor_id: "peer1", event_id: "message-1" } } as LedgerEvent,
      deps,
    );

    expect(updateReadStatus).toHaveBeenCalledWith("message-1", "peer1", "g1");
    expect(refreshActors).toHaveBeenCalledWith("g1", { includeUnread: true });
    expect(appendEvent).not.toHaveBeenCalled();
  });

  it("projects runtime delivery onto the source message without appending a UI event", () => {
    const { deps, appendEvent, updateObligationStatus } = processorDeps();
    processLedgerEvent(
      "g1",
      {
        kind: "runtime.delivery",
        data: { source_event_id: "message-1", actor_id: "peer1", state: "accepted" },
      } as LedgerEvent,
      deps,
    );

    expect(updateObligationStatus).toHaveBeenCalledWith(
      "message-1",
      { actorId: "peer1", deliveryState: "accepted", deliveryReason: "" },
      "g1",
    );
    expect(appendEvent).not.toHaveBeenCalled();
  });

  it("carries a failed delivery's cause code with its diagnostic text", () => {
    const { deps, updateObligationStatus } = processorDeps();
    processLedgerEvent(
      "g1",
      {
        kind: "runtime.delivery",
        data: {
          source_event_id: "message-1",
          actor_id: "peer1",
          state: "failed",
          reason: "The agent exited (code 1); check its terminal, then retry",
          reason_code: "agent_not_running",
        },
      } as LedgerEvent,
      deps,
    );

    expect(updateObligationStatus).toHaveBeenCalledWith(
      "message-1",
      {
        actorId: "peer1",
        deliveryState: "failed",
        deliveryReason: "The agent exited (code 1); check its terminal, then retry",
        deliveryReasonCode: "agent_not_running",
      },
      "g1",
    );
  });

  it("says when a member ends on its own with an error, once", () => {
    const { deps, showError } = processorDeps();
    const stop = (data: Record<string, unknown>) =>
      ({ kind: "actor.stop", data: { actor_id: "peer1", ...data } }) as LedgerEvent;
    const crashed = stop({ reason: "process_exit", exit_code: 3 });

    processLedgerEvent("g1", crashed, { ...deps, alreadyProcessed: true });
    processLedgerEvent("g1", stop({ reason: "process_exit", exit_code: 0 }), deps);
    processLedgerEvent("g1", stop({ reason: "process_exit", exit_code: null }), deps);
    processLedgerEvent("g1", stop({ reason: "user", exit_code: 1 }), deps);
    expect(showError).not.toHaveBeenCalled();

    processLedgerEvent("g1", crashed, {
      ...deps,
      actors: [{ id: "peer1", title: "Reviewer" } as Actor],
    });
    expect(showError).toHaveBeenCalledOnce();
    expect(showError.mock.calls[0][0]).toContain("Reviewer");
    expect(showError.mock.calls[0][0]).toContain("3");
  });

  it("projects reply cancellation onto all source recipients", () => {
    const { deps, appendEvent, updateObligationStatus } = processorDeps();
    processLedgerEvent(
      "g1",
      {
        kind: "chat.reply_request.cancelled",
        data: { source_event_id: "message-1" },
      } as LedgerEvent,
      deps,
    );

    expect(updateObligationStatus).toHaveBeenCalledWith("message-1", { cancelled: true }, "g1");
    expect(appendEvent).not.toHaveBeenCalled();
  });

  it("forwards cancel reason when a removed requester's request is closed by system", () => {
    const { deps, appendEvent, updateObligationStatus } = processorDeps();
    processLedgerEvent(
      "g1",
      {
        kind: "chat.reply_request.cancelled",
        by: "system",
        data: { source_event_id: "message-2", reason: "requester_removed", actor_id: "peer-1" },
      } as LedgerEvent,
      deps,
    );

    expect(updateObligationStatus).toHaveBeenCalledWith(
      "message-2",
      { cancelled: true, cancelReason: "requester_removed" },
      "g1",
    );
    expect(appendEvent).not.toHaveBeenCalled();

    updateObligationStatus.mockClear();
    processLedgerEvent(
      "g1",
      {
        kind: "chat.reply_request.cancelled",
        by: "user",
        data: { source_event_id: "message-3", reason: "requester_removed" },
      } as LedgerEvent,
      deps,
    );
    expect(updateObligationStatus).toHaveBeenCalledWith("message-3", { cancelled: true }, "g1");
  });
});

describe("Group work view unread state", () => {
  it("counts a new message while a covering view is open, even at the bottom", () => {
    const { deps } = processorDeps();
    deps.incrementChatUnread = vi.fn();
    useGroupStore.setState({ chatByGroup: {} });
    useUIStore.setState({
      activeTab: "chat",
      chatSessions: {},
      isSmallScreen: false,
      workspaceFileViewerGroupId: "",
      chatObscuringViews: 0,
    });
    const event = {
      id: "covered-reply",
      kind: "chat.message",
      by: "actor-1",
      data: { text: "Work finished", to: ["user"], message_mode: "send" },
    } as LedgerEvent;
    const release = useUIStore.getState().registerChatObscuringView();
    try {
      processLedgerEvent("g1", event, deps);
      expect(deps.incrementChatUnread).toHaveBeenCalledWith("g1");
    } finally {
      release();
    }
    vi.mocked(deps.incrementChatUnread).mockClear();
    processLedgerEvent("g1", { ...event, id: "visible-reply" }, deps);
    expect(deps.incrementChatUnread).not.toHaveBeenCalled();
  });

  it("counts replies while the message viewport is hidden even if it was at the bottom", () => {
    const { deps } = processorDeps();
    deps.incrementChatUnread = vi.fn();
    useGroupStore.setState({ chatByGroup: {} });
    useUIStore.setState({ activeTab: "chat", chatSessions: {}, isSmallScreen: false });
    const event = {
      id: "reply-1",
      kind: "chat.message",
      by: "actor-1",
      data: { text: "Work finished", to: ["user"], message_mode: "send" },
    } as LedgerEvent;
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    processLedgerEvent("g1", event, deps);
    expect(deps.incrementChatUnread).toHaveBeenCalledWith("g1");
    vi.mocked(deps.incrementChatUnread).mockClear();
    useUIStore.getState().setGroupWorkView("g1", "messages");
    processLedgerEvent("g1", { ...event, id: "reply-2" }, deps);
    expect(deps.incrementChatUnread).not.toHaveBeenCalled();
  });
});

describe("live events already present in another chat view", () => {
  it.each([
    ["sender history", "mail"],
    ["context window", "send"],
  ] as const)(
    "appends and counts a new event from %s (%s) once, then refreshes actor badges",
    (view, mode) => {
      const event = {
        id: `other-view-${view}`,
        kind: "chat.message",
        by: "actor-1",
        data: { text: "Arrived before the live frame", message_mode: mode, to: ["recipient"] },
      } as LedgerEvent;
      const groupId = `group-${view}`;
      useGroupStore.setState({ chatByGroup: {} });
      useGroupStore.getState().setEvents([], groupId);
      if (view === "sender history") {
        useGroupStore
          .getState()
          .setSenderHistory(
            {
              key: "actor-1",
              senders: ["actor-1"],
              events: [event],
              messageRevision: 0,
              receiptRevision: 0,
            },
            groupId,
          );
      } else {
        useGroupStore
          .getState()
          .setChatWindow(
            {
              groupId,
              centerEventId: event.id!,
              centerIndex: 0,
              events: [event],
              hasMoreBefore: false,
              hasMoreAfter: false,
            },
            groupId,
          );
      }
      const { deps, refreshActors } = processorDeps();
      deps.appendEvent = useGroupStore.getState().appendEvent;
      deps.actors = [{ id: "recipient" }] as LedgerEventProcessorDeps["actors"];
      deps.incrementChatUnread = vi.fn();
      deps.incrementActorUnread = vi.fn();
      deps.incrementWebModelQueued = vi.fn();
      deps.chatAtBottom = false;

      processLedgerEvent(groupId, event, deps);
      deps.alreadyProcessed = true;
      processLedgerEvent(groupId, event, deps);

      expect(useGroupStore.getState().chatByGroup[groupId].events.map((item) => item.id)).toEqual([
        event.id,
      ]);
      expect(deps.incrementChatUnread).toHaveBeenCalledOnce();
      expect(deps.incrementChatUnread).toHaveBeenCalledWith(groupId);
      expect(refreshActors).toHaveBeenCalledOnce();
      expect(refreshActors).toHaveBeenCalledWith(groupId, { includeUnread: true });
      expect(deps.incrementActorUnread).not.toHaveBeenCalled();
      expect(deps.incrementWebModelQueued).not.toHaveBeenCalled();
    },
  );
});

it("keeps Connect cancellation evidence for propagation while updating obligations", () => {
  const { deps, appendEvent, updateObligationStatus } = processorDeps();
  const event: LedgerEvent = {
    kind: "chat.reply_request.cancelled",
    data: { source_event_id: "source", connect_cancel: { delivery_id: "cancel" } },
  };
  processLedgerEvent("group", event, deps);
  expect(appendEvent).toHaveBeenCalledWith(event, "group");
  expect(updateObligationStatus).toHaveBeenCalledWith("source", { cancelled: true }, "group");
});

it("refreshes scope authority for scope mutations instead of applying historical scope fields", () => {
  const { deps } = processorDeps();
  for (const kind of ["group.set_active_scope", "group.attach", "group.detach_scope"]) {
    processLedgerEvent(
      "g",
      { id: kind, group_id: "g", kind, scope_key: "historical", data: {} } as LedgerEvent,
      deps,
    );
  }
  expect(deps.onGroupScopeChanged).toHaveBeenCalledTimes(3);
});

describe("a sent message whose HTTP receipt and live frame race", () => {
  const groupId = "g_race";
  // Two separate objects with one id, as the network delivers them: the
  // receipt carries no recipient statuses, the live frame is initialised here.
  const copy = (): LedgerEvent => ({
    id: "sent-1",
    kind: "chat.message",
    group_id: groupId,
    by: "user",
    data: { text: "Please check Friday's meeting time.", message_mode: "send", to: ["peer1"] },
  });
  const delivery = (state: string, extra: Record<string, string> = {}): LedgerEvent => ({
    kind: "runtime.delivery",
    data: { source_event_id: "sent-1", actor_id: "peer1", state, ...extra },
  });
  const failed = delivery("failed", {
    reason: "The agent exited (code 1); check its terminal, then retry",
    reason_code: "agent_not_running",
  });

  function liveDeps() {
    groupViewCache.clear();
    // The Group's members, not the runtime list: hiding member runtimes empties deps.actors.
    useGroupStore.setState({
      chatByGroup: {},
      selectedGroupId: groupId,
      actors: [{ id: "peer1" }] as Actor[],
    });
    useGroupStore.getState().setEvents([], groupId);
    const { deps } = processorDeps();
    deps.appendEvent = useGroupStore.getState().appendEvent;
    deps.updateObligationStatus = useGroupStore.getState().updateObligationStatus;
    deps.actors = [];
    return deps;
  }
  const stored = () => useGroupStore.getState().chatByGroup[groupId].events;
  const peerStatus = () => stored().find((e) => e.id === "sent-1")?._obligation_status?.peer1;

  it("shows a failure that follows a receipt written before the live frame", () => {
    const deps = liveDeps();
    const receipt = copy();
    const live = copy();
    expect(receipt).not.toBe(live);

    useGroupStore.getState().appendEvent(receipt, groupId);
    expect(peerStatus()).toBeUndefined();
    processLedgerEvent(groupId, live, deps);
    expect(stored().filter((e) => e.id === "sent-1")).toHaveLength(1);
    expect(peerStatus()).toMatchObject({ delivery_state: "" });

    processLedgerEvent(groupId, delivery("claimed"), deps);
    processLedgerEvent(groupId, failed, deps);
    expect(peerStatus()).toMatchObject({
      delivery_state: "failed",
      delivery_reason_code: "agent_not_running",
    });

    processLedgerEvent(groupId, delivery("claimed"), deps);
    processLedgerEvent(groupId, delivery("accepted"), deps);
    expect(peerStatus()).toMatchObject({ delivery_state: "accepted" });
    expect(peerStatus()?.delivery_reason || "").toBe("");
    expect(peerStatus()?.delivery_reason_code).toBeUndefined();
    expect(stored().filter((e) => e.id === "sent-1")).toHaveLength(1);
  });

  it.each([
    ["a receipt without statuses", () => undefined],
    [
      "a receipt with a blank status table",
      () => ({
        peer1: { replied: false, reply_requested: false, cancelled: false, delivery_state: "" },
      }),
    ],
  ] as const)("keeps a failure the live frame already showed when %s arrives late", (_, table) => {
    const deps = liveDeps();
    processLedgerEvent(groupId, copy(), deps);
    processLedgerEvent(groupId, delivery("claimed"), deps);
    processLedgerEvent(groupId, failed, deps);
    expect(peerStatus()).toMatchObject({ delivery_state: "failed" });

    const receipt = copy();
    const blank = table();
    if (blank) receipt._obligation_status = blank;
    useGroupStore.getState().appendEvent(receipt, groupId);

    expect(stored().filter((e) => e.id === "sent-1")).toHaveLength(1);
    expect(peerStatus()).toMatchObject({
      delivery_state: "failed",
      delivery_reason_code: "agent_not_running",
    });
  });

  it("takes another Group's recipients from its cached members, never from the open page", () => {
    const deps = liveDeps();
    useGroupStore.setState({ selectedGroupId: "g_open" });
    saveGroupView(groupId, { actors: [{ id: "peer1" }] as Actor[] });
    processLedgerEvent(groupId, copy(), deps);
    expect(peerStatus()).toMatchObject({ delivery_state: "" });

    const uncached = { ...copy(), id: "sent-2", group_id: "g_uncached" };
    useGroupStore.getState().setEvents([], "g_uncached");
    processLedgerEvent("g_uncached", uncached, deps);
    expect(
      useGroupStore.getState().chatByGroup.g_uncached.events[0]._obligation_status,
    ).toBeUndefined();
  });
});

describe("access restored by a message", () => {
  const groupId = "g_access";
  const actors: Actor[] = [
    { id: "lead", role: "foreman", enabled: false },
    { id: "peer", role: "peer", enabled: false },
    { id: "online", role: "peer", enabled: true },
  ];
  const message = (by: string, to: string[], extra = {}): LedgerEvent => ({
    id: "direct",
    kind: "chat.message",
    by,
    data: { text: "Check the draft", message_mode: "send", to, ...extra },
  });
  const chet = { _cccc_chet_group_generation: "current" };

  beforeEach(() => {
    useGroupStore.setState({
      selectedGroupId: groupId,
      groupDoc: { group_id: groupId, generation: "current" },
      actors,
      chatByGroup: {},
    });
  });

  it.each([
    message("user", ["peer"]),
    message("user", ["@peers", "@foreman"]),
    message("user", ["@all", "peer"]),
    message("user", ["peer"], { message_mode: "request_reply" }),
    message("user", ["peer"], { reply_to: "previous" }),
    message("svc:chet", ["peer"], chet),
  ])("checks the full member list for a direct request from $by to $data.to", (event) => {
    const { deps, refreshActors } = processorDeps();
    // Hidden tabs leave deps.actors empty.
    processLedgerEvent(groupId, event, deps);
    expect(refreshActors.mock.calls).toEqual([[groupId, { includeUnread: false }]]);
    expect(useGroupStore.getState().actors[1].enabled).toBe(false);
  });

  it.each([
    message("user", ["online"]),
    message("user", ["@all"]),
    message("user", ["@peers"]),
    message("user", ["peer"], { message_mode: "mail" }),
    message("user", ["peer"], { answer: { option_id: "A" } }),
    message("online", ["peer"]),
    message("other::user", ["peer"]),
    message("svc:chet", ["peer"], { _cccc_chet_group_generation: "old" }),
    message("svc:chet", ["peer"], { ...chet, _cccc_chet_on_behalf_of: "user" }),
  ])("skips an access read for $by to $data.to ($data.message_mode)", (event) => {
    const { deps, refreshActors } = processorDeps();
    processLedgerEvent(groupId, event, { ...deps, actors });
    expect(refreshActors).not.toHaveBeenCalled();
  });

  it("leaves other Groups and replays alone and reuses an unread refresh for a known message", () => {
    const { deps, refreshActors } = processorDeps();
    const event = message("user", ["peer"]);
    processLedgerEvent("other", event, deps);
    processLedgerEvent(groupId, event, { ...deps, alreadyProcessed: true });
    expect(refreshActors).not.toHaveBeenCalled();
    const bucket = getGroupChatBucket({}, groupId);
    useGroupStore.setState({ chatByGroup: { [groupId]: { ...bucket, events: [event] } } });
    processLedgerEvent(groupId, event, { ...deps, actors });
    expect(refreshActors.mock.calls).toEqual([[groupId, { includeUnread: true }]]);
  });
});

describe("member list reload after a ledger event", () => {
  const groupId = "g_shared_read";
  const answers: Array<(actors: Actor[]) => void> = [];

  beforeEach(() => {
    answers.length = 0;
    // Only HTTP is replaced: fetchActors and its shared read stay real.
    vi.stubGlobal(
      "fetch",
      vi.fn(
        () =>
          new Promise((resolve) => {
            answers.push((actors) =>
              resolve({
                ok: true,
                status: 200,
                statusText: "OK",
                text: async () => JSON.stringify({ ok: true, result: { actors } }),
              }),
            );
          }),
      ),
    );
    refreshActorsInFlight.clear();
    refreshActorsQueued.clear();
    internalActorsRequestEpochByGroup.clear();
    clearActorsReadOnlyRequest(groupId);
    groupViewCache.clear();
    useGroupStore.setState({
      selectedGroupId: groupId,
      actors: [{ id: "peer", running: true }],
      internalRuntimeActorsByGroup: {},
      groups: [{ group_id: groupId, title: "Fixture", topic: "", state: "active" }],
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const failure = (reason_code: string) =>
    ({
      kind: "runtime.delivery",
      data: {
        actor_id: "peer",
        source_event_id: "e1",
        state: "failed",
        reason_code,
        retryable: true,
      },
    }) as unknown as LedgerEvent;
  const working: Actor = { id: "peer", running: true };
  const gated: Actor = { id: "peer", running: false, runtime_manual_start_required: true };
  const storeDeps = () => {
    const { deps } = processorDeps();
    deps.refreshActors = useGroupStore.getState().refreshActors;
    return deps;
  };

  it("reads past an older poll when a direct message can restore access", async () => {
    const actor = { id: "peer", enabled: false };
    useGroupStore.setState({ actors: [actor], chatByGroup: {} });
    const poll = useGroupStore.getState().refreshInternalRuntimeActors(groupId);
    expect(answers).toHaveLength(1);
    const incrementWebModelQueued = vi.fn();
    processLedgerEvent(
      groupId,
      { id: "new", kind: "chat.message", by: "user", data: { to: ["peer"], message_mode: "send" } },
      { ...storeDeps(), actors: [actor], incrementWebModelQueued },
    );
    expect(incrementWebModelQueued).toHaveBeenCalledExactlyOnceWith(["peer"]);
    expect(answers).toHaveLength(2);
    answers[0]([actor]);
    await poll;
    answers[1]([{ ...actor, enabled: true }]);
    await vi.waitFor(() => expect(useGroupStore.getState().actors[0].enabled).toBe(true));
  });
  const shownActors = () => useGroupStore.getState().actors;
  const settled = () => vi.waitFor(() => expect(refreshActorsInFlight.has(groupId)).toBe(false));

  it.each([
    {
      reason_code: "resume_workspace",
      shown: { runtime_session_refused_reason: "resume_workspace" },
    },
    { reason_code: "resume_paused", shown: { runtime_session_status: "resume_failed" } },
    { reason_code: "credential_rejected", shown: { runtime_manual_start_required: true } },
  ])(
    "does not settle for a read that left before the failure ($reason_code)",
    async ({ reason_code, shown }) => {
      const { deps } = processorDeps();
      deps.refreshActors = useGroupStore.getState().refreshActors;
      // The minute poll's read is still out when the failure arrives.
      const poll = useGroupStore.getState().refreshInternalRuntimeActors(groupId);
      expect(answers).toHaveLength(1);
      processLedgerEvent(
        groupId,
        {
          kind: "runtime.delivery",
          data: {
            actor_id: "peer",
            source_event_id: "e1",
            state: "failed",
            reason_code,
            retryable: true,
          },
        } as unknown as LedgerEvent,
        deps,
      );
      const stopped = { id: "peer", running: false, ...shown } as Actor;
      answers[0]([{ id: "peer", running: true }]);
      await poll;
      await vi.waitFor(() => {
        for (const answer of answers.slice(1)) answer([stopped]);
        expect(refreshActorsInFlight.has(groupId)).toBe(false);
      });
      expect(useGroupStore.getState().actors).toEqual([stopped]);
    },
  );

  it("brings the hint back after an initial load that left before the failure lands last", async () => {
    for (const read of [
      "fetchGroup",
      "fetchLedgerTail",
      "fetchContext",
      "fetchSettings",
      "fetchPresentation",
    ] as const) {
      vi.spyOn(api, read).mockResolvedValue({
        ok: false,
        error: { code: "fixture", message: "Fixture read" },
      });
    }
    const deps = storeDeps();
    void useGroupStore.getState().loadGroup(groupId);
    expect(answers).toHaveLength(1);
    processLedgerEvent(groupId, failure("credential_rejected"), deps);
    expect(answers).toHaveLength(2);
    answers[1]([gated]);
    await vi.waitFor(() => expect(shownActors()).toEqual([gated]));
    // The initial load's answer is older than the failure and still wins when it lands.
    answers[0]([working]);
    await vi.waitFor(() => expect(shownActors()).toEqual([working]));
    // Its follow-up full read runs on the next timer turn and brings the hint back.
    await vi.waitFor(() => expect(answers).toHaveLength(3));
    answers[2]([{ ...gated, unread_count: 0 }]);
    await settled();
    expect(shownActors()).toEqual([{ ...gated, unread_count: 0 }]);
    // The load reads its presentation a moment later; let that finish against the stub.
    await vi.waitFor(() => expect(api.fetchPresentation).toHaveBeenCalledOnce());
  });

  it("reloads when the gate closes again while the member still shows the first close", async () => {
    useGroupStore.setState({ actors: [gated] });
    const deps = storeDeps();
    // A manual start reloads the list, and that read is served while the member runs.
    processLedgerEvent(
      groupId,
      { kind: "actor.start", data: { actor_id: "peer" } } as unknown as LedgerEvent,
      deps,
    );
    expect(answers).toHaveLength(1);
    // The key is still wrong: the gate closes again before that read answers.
    processLedgerEvent(groupId, failure("credential_rejected"), deps);
    answers[0]([working]);
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    answers[1]([gated]);
    await settled();
    expect(shownActors()).toEqual([gated]);
  });

  it("commits the reload after a slower full read that left before the failure", async () => {
    const deps = storeDeps();
    // A full read with unread counts is out, as after a Mail read.
    void useGroupStore.getState().refreshActors(groupId, { includeUnread: true });
    expect(answers).toHaveLength(1);
    processLedgerEvent(groupId, failure("context_window_exceeded"), deps);
    // The reload waits behind it instead of reading alongside it.
    expect(answers).toHaveLength(1);
    answers[0]([{ ...working, unread_count: 3 }]);
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    answers[1]([gated]);
    await settled();
    // The reload has no unread counts, so the count from the full read stays.
    expect(shownActors()).toEqual([{ ...gated, unread_count: 3 }]);
  });
});
