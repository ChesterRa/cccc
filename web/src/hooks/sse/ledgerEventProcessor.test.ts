// @vitest-environment happy-dom
import { useUIStore } from "../../stores/useUIStore";
import { useGroupStore } from "../../stores/useGroupStore";
import { groupViewCache, saveGroupView } from "../../stores/groupStoreCore";
import { describe, expect, it, vi } from "vite-plus/test";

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
