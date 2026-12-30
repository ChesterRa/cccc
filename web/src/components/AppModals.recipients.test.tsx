// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type {
  Actor,
  GroupDoc,
  LedgerEvent,
  LedgerEventStatusPayload,
  LocalSessionRecovery,
} from "../types";
import type { RecipientsModalProps } from "./modals/RecipientsModal";

const mocks = vi.hoisted(() => ({
  fetchLedgerStatuses: vi.fn(),
  fetchLocalSessionRecovery: vi.fn(),
  deliverMessage: vi.fn(),
  cancelReplyRequest: vi.fn(),
  recipientsProps: vi.fn(),
  openMember: vi.fn(),
  t: (key: string) => key,
}));

vi.mock("react-i18next", async (original) => ({
  ...(await original<typeof import("react-i18next")>()),
  useTranslation: () => ({ t: mocks.t }),
}));
vi.mock("../services/api", () => ({
  fetchGroupPrompts: async () => ({ ok: true, result: { help: { content: "" } } }),
  listActorProfiles: async () => ({ ok: true, result: { profiles: [] } }),
  fetchLedgerStatuses: (...args: unknown[]) => mocks.fetchLedgerStatuses(...args),
  deliverMessage: (...args: unknown[]) => mocks.deliverMessage(...args),
  cancelReplyRequest: (...args: unknown[]) => mocks.cancelReplyRequest(...args),
}));
vi.mock("../services/api/localSessions", () => ({
  fetchLocalSessionRecovery: mocks.fetchLocalSessionRecovery,
}));
vi.mock("./modals/ActorConfigModal", () => ({ ActorConfigModal: () => null }));
vi.mock("./layout/MobileMenuSheet", () => ({ MobileMenuSheet: () => null }));
vi.mock("./modals/CreateGroupModal", () => ({ CreateGroupModal: () => null }));
vi.mock("./modals/GroupEditModal", () => ({ GroupEditModal: () => null }));
vi.mock("./modals/InboxModal", () => ({ InboxModal: () => null }));
vi.mock("./presentation/PresentationPinModal", () => ({ PresentationPinModal: () => null }));
vi.mock("./modals/RelayMessageModal", () => ({ RelayMessageModal: () => null }));
vi.mock("./modals/RecipientsModal", () => ({
  RecipientsModal: (props: RecipientsModalProps) => {
    mocks.recipientsProps(props);
    return null;
  },
}));

import { AppModals } from "./AppModals";
import { i18nReady } from "../i18n";
import { useGroupStore, useModalStore, useUIStore } from "../stores";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function workerActor(overrides: Partial<Actor> = {}): Actor {
  return {
    id: "worker",
    role: "peer",
    enabled: false,
    running: false,
    runtime: "codex",
    ...overrides,
  };
}

function sendEvent(waitingReason?: string): LedgerEvent {
  return {
    id: "evt-send-1",
    kind: "chat.message",
    by: "user",
    ts: "2026-11-22T12:00:00Z",
    data: { text: "Please check", to: ["worker"], message_mode: "send" },
    _obligation_status: {
      worker: {
        replied: false,
        reply_requested: false,
        cancelled: false,
        delivery_state: "",
        ...(waitingReason ? { waiting_reason: waitingReason } : {}),
      },
    },
  };
}

function statusResponse(status: LedgerEventStatusPayload) {
  return { ok: true as const, result: { statuses: { "evt-send-1": status } } };
}

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

async function renderModals(canManageGroups = true) {
  await act(async () =>
    root.render(
      <AppModals
        codexVoice={{} as React.ComponentProps<typeof AppModals>["codexVoice"]}
        isDark={false}
        theme="light"
        textScale={100}
        ccccHome="/fixture-only"
        composerRef={createRef()}
        onStartReply={vi.fn()}
        onNativeActorCreated={vi.fn()}
        onThemeChange={vi.fn()}
        onTextScaleChange={vi.fn()}
        onDeleteGroup={vi.fn()}
        fetchContext={vi.fn()}
        onOpenMember={mocks.openMember}
        canManageGroups={canManageGroups}
      />,
    ),
  );
}

function latestRecipientsProps(): RecipientsModalProps {
  const calls = mocks.recipientsProps.mock.calls;
  expect(calls.length).toBeGreaterThan(0);
  return calls[calls.length - 1][0] as RecipientsModalProps;
}

describe("AppModals RecipientsModal status refresh", () => {
  beforeEach(async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    vi.clearAllMocks();
    mocks.fetchLocalSessionRecovery.mockReset();
    mocks.fetchLedgerStatuses.mockResolvedValue({ ok: true, result: { statuses: {} } });
    mocks.deliverMessage.mockResolvedValue({ ok: true, result: {} });
    mocks.cancelReplyRequest.mockResolvedValue({ ok: true, result: {} });
    useModalStore.setState({
      modals: { ...useModalStore.getState().modals },
      recipientsEventId: null,
      editingActor: null,
    });
    useUIStore.setState({ activeTab: "chat", chatSessions: {}, busy: "", isSmallScreen: false });
    useGroupStore.setState({
      selectedGroupId: "g_a",
      groupDoc: { group_id: "g_a", state: "paused" } as GroupDoc,
      groups: [{ group_id: "g_a", state: "paused" }],
      actors: [workerActor({ enabled: false })],
      selectedGroupActorStatusProvisional: false,
      runtimes: [],
      chatByGroup: {},
    });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await renderModals();
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    useModalStore.setState({ recipientsEventId: null });
    useUIStore.getState().dismissError();
    useUIStore.getState().dismissNotice();
  });

  async function openFailedReply(admin: boolean) {
    const event = sendEvent();
    event.group_id = "g_a";
    event.data = { text: "Check", to: ["worker"], message_mode: "request_reply" };
    event._obligation_status = {
      worker: {
        reply_requested: true,
        replied: false,
        cancelled: false,
        delivery_state: "accepted",
      },
    };
    const actor = workerActor({
      created_at: "2026-11-21T00:00:00Z",
      generation: "v1",
      running: true,
      enabled: true,
      effective_working_state: "error",
      effective_working_reason: "Too many requests",
    });
    await act(async () => {
      useUIStore.setState({ isWebAdmin: admin, webReadOnly: false });
      useGroupStore.setState({ actors: [actor], selectedGroupActorsHydrating: false });
      useGroupStore.getState().setEvents([event], "g_a");
      useModalStore.getState().setRecipientsModal(event.id!);
    });
    return actor;
  }

  it("withdraws the error on recovery and rejects clicks left over from a prior member", async () => {
    const actor = await openFailedReply(true);
    const open = latestRecipientsProps().currentErrors?.get("worker");
    expect(open?.detail).toBe("Too many requests");
    expect(open?.onSwitch).toBeDefined();
    await act(async () =>
      useGroupStore
        .getState()
        .updateActorActivity(
          [{ id: "worker", running: true, effective_working_state: "idle" }],
          "g_a",
        ),
    );
    expect(latestRecipientsProps().currentErrors).toBeUndefined();
    await act(async () => {
      useGroupStore.setState({ actors: [{ ...actor, generation: "v2" }] });
    });
    await act(async () => {
      open?.onSwitch?.();
      open?.onViewTerminal?.();
    });
    expect(useModalStore.getState().editingActor).toBeNull();
    expect(mocks.openMember).not.toHaveBeenCalled();
  });

  it("only offers an administrator the existing editor, never a resend", async () => {
    const actor = await openFailedReply(false);
    const detail = latestRecipientsProps().currentErrors?.get("worker");
    expect(detail?.onSwitch).toBeUndefined();
    detail?.onViewTerminal?.();
    expect(mocks.openMember).toHaveBeenCalledWith("g_a", "worker");
    await act(async () => {
      useUIStore.setState({ isWebAdmin: true });
    });
    await act(async () => latestRecipientsProps().currentErrors?.get("worker")?.onSwitch?.());
    expect(useModalStore.getState().recipientsEventId).toBeNull();
    expect(useModalStore.getState().editingActor).toEqual(actor);
    expect(mocks.deliverMessage).not.toHaveBeenCalled();
  });

  const device = workerActor({
    enabled: true,
    generation: "worker-generation",
    external_session_id: "remote:fixture-device-session",
    external_session_kind: "device",
  });
  const deliveryInProgress = {
    ok: false,
    error: { code: "delivery_in_progress", message: "message is already queued for actor: worker" },
  };

  function deviceRecovery(state: LocalSessionRecovery["recovery"]["state"]) {
    return {
      ok: true,
      result: {
        group_id: "g_a",
        actor_id: device.id,
        source_id: device.external_session_id,
        remote: true,
        recovery: { state, cwd: null, shell: "posix", command: "" },
      },
    };
  }

  async function openDeviceRecipients() {
    await act(async () => {
      useGroupStore.setState({ actors: [device] });
      useGroupStore.getState().setEvents([sendEvent()], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });
    expect(mocks.fetchLocalSessionRecovery).not.toHaveBeenCalled();
    mocks.deliverMessage.mockResolvedValueOnce(deliveryInProgress);
  }

  it("offers the existing member recovery action after a queued send to a revoked device grant", async () => {
    await openDeviceRecipients();
    mocks.fetchLocalSessionRecovery.mockResolvedValueOnce(deviceRecovery("device_access_ended"));

    await act(async () => latestRecipientsProps().onDeliver(device.id, false));

    expect(mocks.deliverMessage).toHaveBeenCalledExactlyOnceWith(
      "g_a",
      "evt-send-1",
      [device.id],
      false,
    );
    expect(mocks.fetchLocalSessionRecovery).toHaveBeenCalledExactlyOnceWith("g_a", device.id);
    expect(useUIStore.getState().errorMsg).toBe("");
    const notice = useUIStore.getState().notice;
    expect(notice).toMatchObject({
      message: "nativeSession.recovery.states.device_access_ended",
      actionLabel: "settings:update.viewMember",
    });
    expect(mocks.openMember).not.toHaveBeenCalled();
    notice?.onAction?.();
    expect(mocks.openMember).toHaveBeenCalledExactlyOnceWith("g_a", device.id);

    await act(async () => {
      useGroupStore.setState({ actors: [{ ...device, generation: "replacement-generation" }] });
      notice?.onAction?.();
    });
    expect(mocks.openMember).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["temporary disconnect", deviceRecovery("disconnected"), true, false],
    ["recovery unavailable", { ok: false, error: { code: "NETWORK_ERROR" } }, true, false],
    ["non-admin sender", deviceRecovery("device_access_ended"), false, false],
    ["explicit uncertain retry", deviceRecovery("device_access_ended"), true, true],
  ] as const)("keeps the delivery error for %s", async (_name, status, admin, force) => {
    await renderModals(admin);
    await openDeviceRecipients();
    mocks.fetchLocalSessionRecovery.mockResolvedValueOnce(status);

    await act(async () => latestRecipientsProps().onDeliver(device.id, force));

    expect(mocks.fetchLocalSessionRecovery).toHaveBeenCalledTimes(admin && !force ? 1 : 0);
    expect(useUIStore.getState().notice).toBeNull();
    expect(useUIStore.getState().errorMsg).toContain("delivery_in_progress");
  });

  it("discards a recovery result after the recipient has switched to another source", async () => {
    await openDeviceRecipients();
    const recovery = deferred<ReturnType<typeof deviceRecovery>>();
    mocks.fetchLocalSessionRecovery.mockReturnValueOnce(recovery.promise);
    await act(async () => latestRecipientsProps().onDeliver(device.id, false));
    expect(mocks.fetchLocalSessionRecovery).toHaveBeenCalledTimes(1);
    expect(useUIStore.getState().notice).toBeNull();

    await act(async () => {
      useGroupStore.setState({
        actors: [{ ...device, external_session_id: "remote:replacement" }],
      });
      recovery.resolve(deviceRecovery("device_access_ended"));
      await recovery.promise;
    });

    expect(useUIStore.getState().notice).toBeNull();
    expect(mocks.openMember).not.toHaveBeenCalled();
    expect(useUIStore.getState().errorMsg).toContain("delivery_in_progress");
  });

  it("refreshes single-event ledger_statuses on open for SSE send messages and on group resume", async () => {
    mocks.fetchLedgerStatuses
      .mockResolvedValueOnce(
        statusResponse({
          obligation_status: {
            worker: {
              replied: false,
              reply_requested: false,
              cancelled: false,
              delivery_state: "",
              waiting_reason: "group_paused",
            },
          },
        }),
      )
      .mockResolvedValueOnce(
        statusResponse({
          obligation_status: {
            worker: {
              replied: false,
              reply_requested: false,
              cancelled: false,
              delivery_state: "",
              waiting_reason: "member_disabled",
            },
          },
        }),
      );

    await act(async () => {
      useGroupStore.getState().setEvents([sendEvent()], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });

    expect(mocks.fetchLedgerStatuses).toHaveBeenCalledTimes(1);
    expect(mocks.fetchLedgerStatuses).toHaveBeenLastCalledWith(
      "g_a",
      ["evt-send-1"],
      expect.objectContaining({ noCache: true, signal: expect.any(AbortSignal) }),
    );
    expect(latestRecipientsProps().entries[0]?.waitingReason).toBe("group_paused");

    // Resuming the Group while the recipient actor remains disabled must trigger a fresh read.
    await act(async () => {
      useGroupStore.setState({
        groupDoc: { group_id: "g_a", state: "active" } as GroupDoc,
        groups: [{ group_id: "g_a", state: "active" }],
      });
    });

    expect(mocks.fetchLedgerStatuses).toHaveBeenCalledTimes(2);
    expect(latestRecipientsProps().entries[0]?.waitingReason).toBe("member_disabled");
  });

  it("does not overwrite a newer live SSE delivery receipt with a late open-refresh snapshot", async () => {
    const slowRefresh = deferred<ReturnType<typeof statusResponse>>();
    mocks.fetchLedgerStatuses.mockImplementationOnce(() => slowRefresh.promise);

    await act(async () => {
      useGroupStore.getState().setEvents([sendEvent("group_paused")], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });

    await act(async () => {
      useGroupStore
        .getState()
        .updateObligationStatus(
          "evt-send-1",
          {
            actorId: "worker",
            deliveryState: "accepted",
            deliveryReason: "",
            deliveryEvidence: "terminal_written",
            waitingReason: undefined,
          },
          "g_a",
        );
    });

    await act(async () => {
      slowRefresh.resolve(
        statusResponse({
          obligation_status: {
            worker: {
              replied: false,
              reply_requested: false,
              cancelled: false,
              delivery_state: "failed",
              delivery_reason: "member is not running",
              delivery_reason_code: "agent_not_running",
              waiting_reason: "group_paused",
            },
          },
        }),
      );
      await slowRefresh.promise;
    });

    expect(latestRecipientsProps().entries[0]).toMatchObject({
      deliveryState: "accepted",
      deliveryReasonCode: undefined,
      deliveryEvidence: "terminal_written",
      waitingReason: undefined,
    });
  });

  it("aborts superseded refresh requests and ignores out-of-order late responses", async () => {
    const firstRefresh = deferred<ReturnType<typeof statusResponse>>();
    const secondRefresh = deferred<ReturnType<typeof statusResponse>>();
    const signals: AbortSignal[] = [];
    mocks.fetchLedgerStatuses
      .mockImplementationOnce((_gid, _ids, init: { signal: AbortSignal }) => {
        signals.push(init.signal);
        return firstRefresh.promise;
      })
      .mockImplementationOnce((_gid, _ids, init: { signal: AbortSignal }) => {
        signals.push(init.signal);
        return secondRefresh.promise;
      });

    await act(async () => {
      useGroupStore.getState().setEvents([sendEvent("group_paused")], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });
    expect(signals[0]?.aborted).toBe(false);

    await act(async () => {
      useGroupStore.setState({
        groupDoc: { group_id: "g_a", state: "active" } as GroupDoc,
        groups: [{ group_id: "g_a", state: "active" }],
      });
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    await act(async () => {
      secondRefresh.resolve(
        statusResponse({
          obligation_status: {
            worker: {
              replied: false,
              reply_requested: false,
              cancelled: false,
              delivery_state: "",
              waiting_reason: "member_disabled",
            },
          },
        }),
      );
      await secondRefresh.promise;
    });
    expect(latestRecipientsProps().entries[0]?.waitingReason).toBe("member_disabled");

    // Resolving the aborted first request late must not restore the stale reason.
    await act(async () => {
      firstRefresh.resolve(
        statusResponse({
          obligation_status: {
            worker: {
              replied: false,
              reply_requested: false,
              cancelled: false,
              delivery_state: "",
              waiting_reason: "group_paused",
            },
          },
        }),
      );
      await firstRefresh.promise;
    });
    expect(latestRecipientsProps().entries[0]?.waitingReason).toBe("member_disabled");
  });

  it("aborts in-flight refresh on modal close and cancels passive refresh before manual Send now", async () => {
    const openRefresh = deferred<ReturnType<typeof statusResponse>>();
    const deliverRefresh = deferred<ReturnType<typeof statusResponse>>();
    const signals: AbortSignal[] = [];
    mocks.fetchLedgerStatuses
      .mockImplementationOnce((_gid, _ids, init: { signal: AbortSignal }) => {
        signals.push(init.signal);
        return openRefresh.promise;
      })
      .mockImplementationOnce((_gid, _ids, init: { signal: AbortSignal }) => {
        signals.push(init.signal);
        return deliverRefresh.promise;
      });

    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ enabled: true })] });
      useGroupStore.getState().setEvents([sendEvent("group_paused")], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });
    expect(signals[0]?.aborted).toBe(false);

    await act(async () => {
      latestRecipientsProps().onDeliver("worker", false);
      await Promise.resolve();
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(mocks.deliverMessage).toHaveBeenCalledWith("g_a", "evt-send-1", ["worker"], false);

    await act(async () => {
      deliverRefresh.resolve(
        statusResponse({
          obligation_status: {
            worker: {
              replied: false,
              reply_requested: false,
              cancelled: false,
              delivery_state: "accepted",
              delivery_evidence: "channel_accepted",
            },
          },
        }),
      );
      await deliverRefresh.promise;
    });
    await act(async () => {
      openRefresh.resolve(
        statusResponse({
          obligation_status: {
            worker: {
              replied: false,
              reply_requested: false,
              cancelled: false,
              delivery_state: "",
              waiting_reason: "group_paused",
            },
          },
        }),
      );
      await openRefresh.promise;
    });

    expect(latestRecipientsProps().entries[0]).toMatchObject({
      deliveryState: "accepted",
      deliveryEvidence: "channel_accepted",
      waitingReason: undefined,
    });

    // Closing the modal aborts any newly started in-flight refresh.
    const thirdRefresh = deferred<ReturnType<typeof statusResponse>>();
    mocks.fetchLedgerStatuses.mockImplementationOnce(
      (_gid, _ids, init: { signal: AbortSignal }) => {
        signals.push(init.signal);
        return thirdRefresh.promise;
      },
    );
    await act(async () => {
      useGroupStore.setState({
        groupDoc: { group_id: "g_a", state: "active" } as GroupDoc,
        groups: [{ group_id: "g_a", state: "active" }],
      });
    });
    expect(signals[2]?.aborted).toBe(false);
    await act(async () => useModalStore.getState().setRecipientsModal(null));
    expect(signals[2]?.aborted).toBe(true);
  });

  it("does not abort B's refresh when A's pending deliver or cancel resolves after switching to B", async () => {
    const eventA: LedgerEvent = {
      ...sendEvent("group_paused"),
      id: "evt-req-a",
      data: { text: "Message A", to: ["worker"], message_mode: "request_reply" },
      _obligation_status: {
        worker: {
          replied: false,
          reply_requested: true,
          cancelled: false,
          delivery_state: "",
          waiting_reason: "group_paused",
        },
      },
    };
    const eventB: LedgerEvent = {
      ...sendEvent(),
      id: "evt-send-b",
      data: { text: "Message B", to: ["worker"], message_mode: "send" },
    };

    const deliverA = deferred<{ ok: true; result: Record<string, unknown> }>();
    const cancelA = deferred<{ ok: true; result: Record<string, unknown> }>();
    const refreshB1 = deferred<{
      ok: true;
      result: { statuses: Record<string, LedgerEventStatusPayload> };
    }>();
    const refreshB2 = deferred<{
      ok: true;
      result: { statuses: Record<string, LedgerEventStatusPayload> };
    }>();
    const bSignals: AbortSignal[] = [];

    mocks.deliverMessage.mockImplementationOnce(() => deliverA.promise);
    mocks.cancelReplyRequest.mockImplementationOnce(() => cancelA.promise);
    mocks.fetchLedgerStatuses
      .mockResolvedValueOnce({ ok: true, result: { statuses: {} } })
      .mockImplementationOnce((_gid, _ids, init: { signal: AbortSignal }) => {
        bSignals.push(init.signal);
        return refreshB1.promise;
      })
      .mockResolvedValueOnce({ ok: true, result: { statuses: {} } })
      .mockImplementationOnce((_gid, _ids, init: { signal: AbortSignal }) => {
        bSignals.push(init.signal);
        return refreshB2.promise;
      });

    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ enabled: true })] });
      useGroupStore.getState().setEvents([eventA, eventB], "g_a");
      useModalStore.getState().setRecipientsModal("evt-req-a");
    });
    expect(mocks.fetchLedgerStatuses).toHaveBeenCalledTimes(1);

    // 1. A starts manual delivery (pending), user closes A and opens B before A finishes.
    await act(async () => {
      latestRecipientsProps().onDeliver("worker", false);
    });
    await act(async () => {
      useModalStore.getState().setRecipientsModal("evt-send-b");
    });
    expect(mocks.fetchLedgerStatuses).toHaveBeenCalledTimes(2);
    expect(mocks.fetchLedgerStatuses).toHaveBeenLastCalledWith(
      "g_a",
      ["evt-send-b"],
      expect.objectContaining({ noCache: true, signal: expect.any(AbortSignal) }),
    );
    expect(bSignals[0]?.aborted).toBe(false);

    // A's deliver resolves while B is open: must NOT abort B or refetch A.
    await act(async () => {
      deliverA.resolve({ ok: true, result: {} });
      await deliverA.promise;
    });
    expect(bSignals[0]?.aborted).toBe(false);
    expect(mocks.fetchLedgerStatuses).toHaveBeenCalledTimes(2);

    await act(async () => {
      refreshB1.resolve({
        ok: true,
        result: {
          statuses: {
            "evt-send-b": {
              obligation_status: {
                worker: {
                  replied: false,
                  reply_requested: false,
                  cancelled: false,
                  delivery_state: "",
                  waiting_reason: "member_disabled",
                },
              },
            },
          },
        },
      });
      await refreshB1.promise;
    });
    expect(latestRecipientsProps().canCancelReply).toBe(false);
    expect(latestRecipientsProps().entries[0]?.waitingReason).toBe("member_disabled");

    // 2. Same race guard for cancelReplyRequest: switch back to A, start cancel, switch to B, finish A.
    await act(async () => {
      useModalStore.getState().setRecipientsModal("evt-req-a");
    });
    await act(async () => {
      latestRecipientsProps().onCancelReply();
    });
    await act(async () => {
      useModalStore.getState().setRecipientsModal("evt-send-b");
    });
    expect(mocks.fetchLedgerStatuses).toHaveBeenCalledTimes(4);
    expect(bSignals[1]?.aborted).toBe(false);

    await act(async () => {
      cancelA.resolve({ ok: true, result: {} });
      await cancelA.promise;
    });
    expect(bSignals[1]?.aborted).toBe(false);
    expect(mocks.fetchLedgerStatuses).toHaveBeenCalledTimes(4);

    await act(async () => {
      refreshB2.resolve({
        ok: true,
        result: {
          statuses: {
            "evt-send-b": {
              obligation_status: {
                worker: {
                  replied: false,
                  reply_requested: false,
                  cancelled: false,
                  delivery_state: "",
                  waiting_reason: "group_paused",
                },
              },
            },
          },
        },
      });
      await refreshB2.promise;
    });
    expect(latestRecipientsProps().entries[0]?.waitingReason).toBe("group_paused");
  });

  it("checks the current local member for Mail even before status arrives", async () => {
    const event = sendEvent();
    event.data = { to: ["worker"], message_mode: "mail" };
    delete event._obligation_status;
    await act(async () => {
      useGroupStore.setState({ selectedGroupActorsHydrating: false });
      useGroupStore.getState().setEvents([event], "g_a");
      useModalStore.getState().setRecipientsModal(event.id!);
    });
    expect(latestRecipientsProps().disabledMailRecipients?.has("worker")).toBe(true);

    // The process and Group can stay stopped while the member is re-enabled.
    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ enabled: true, running: false })] });
    });
    expect(latestRecipientsProps().disabledMailRecipients?.has("worker")).toBe(false);

    await act(async () => {
      useGroupStore.setState({ actors: [workerActor()] });
      useGroupStore
        .getState()
        .setEvents(
          [
            {
              ...event,
              data: { dst_group_id: "g_b", dst_to: ["worker"], dst_message_mode: "mail" },
            },
          ],
          "g_a",
        );
    });
    expect(latestRecipientsProps().disabledMailRecipients).toBeUndefined();
  });

  it("localizes a member disabled during Send now without mislabeling a runtime switch", async () => {
    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ enabled: true })] });
      useGroupStore.getState().setEvents([sendEvent()], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });
    for (const reason of ["actor_disabled", "runtime_switch"]) {
      mocks.deliverMessage.mockResolvedValueOnce({
        ok: false,
        error: { code: "delivery_blocked", message: reason, details: { reason } },
      });
      await act(async () => latestRecipientsProps().onDeliver("worker", false));
      expect(useUIStore.getState().errorMsg).toContain(
        reason === "actor_disabled" ? "modals:recipients.memberDisabled" : "runtime_switch",
      );
    }
  });

  it("maps actionable Send Now errors to localized text with original code and keeps unmapped errors raw", async () => {
    await i18nReady;
    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ enabled: true })] });
      useGroupStore.getState().setEvents([sendEvent()], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });

    mocks.deliverMessage.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "delivery_in_progress",
        message: "delivery is already in progress for actor: worker",
      },
    });
    await act(async () => {
      await latestRecipientsProps().onDeliver("worker", false);
    });
    expect(useUIStore.getState().errorMsg).toBe(
      "Delivery is already in progress. No need to send again; recipient status will update when it finishes (delivery_in_progress).",
    );

    mocks.deliverMessage.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "delivery_ambiguous",
        message: "delivery may already have occurred for actor: worker",
      },
    });
    await act(async () => {
      await latestRecipientsProps().onDeliver("worker", false);
    });
    expect(useUIStore.getState().errorMsg).toBe(
      'Delivery may already have occurred. Check the member\'s terminal or wait for a reply; if you need to send it again, reopen recipient status and use "Retry anyway" (delivery_ambiguous).',
    );

    mocks.deliverMessage.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "already_delivered",
        message: "message was already accepted for actor: worker",
      },
    });
    await act(async () => {
      await latestRecipientsProps().onDeliver("worker", false);
    });
    expect(useUIStore.getState().errorMsg).toBe(
      "This message was already handed to the runtime. No need to send it again (already_delivered).",
    );

    mocks.deliverMessage.mockResolvedValueOnce({
      ok: false,
      error: { code: "actor_not_found", message: "Actor missing" },
    });
    await act(async () => {
      await latestRecipientsProps().onDeliver("worker", false);
    });
    expect(useUIStore.getState().errorMsg).toBe("actor_not_found: Actor missing");
  });

  it("names members and the user as the message head's To line does", async () => {
    const event = sendEvent();
    event.data = { text: "Please check", to: ["worker", "user"], message_mode: "send" };
    event._obligation_status = {
      ...event._obligation_status,
      user: { replied: false, reply_requested: false, cancelled: false, delivery_state: "" },
    };
    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ title: "Worker Title" })] });
      useGroupStore.getState().setEvents([event], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });

    const props = latestRecipientsProps();
    expect(props.toLabel).toBe("Worker Title, chat:messageAuthorYou");
    expect(props.entries.map((entry) => [entry.id, entry.label])).toEqual([
      ["worker", "Worker Title"],
      ["user", "chat:messageAuthorYou"],
    ]);
  });

  it("reads an old record without recipients as @all, as its member list does", async () => {
    const event = sendEvent();
    event.data = { text: "Please check", message_mode: "send" };
    delete event._obligation_status;
    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ title: "Worker Title" })] });
      useGroupStore.getState().setEvents([event], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });

    const props = latestRecipientsProps();
    expect(props.toLabel).toBe("@all");
    expect(props.entries.map((entry) => [entry.id, entry.label])).toEqual([
      ["worker", "Worker Title"],
    ]);
  });

  it("keeps another Group's recipients by ID, not this Group's same-ID member", async () => {
    const event = sendEvent();
    event.data = {
      text: "Please check",
      to: ["user"],
      message_mode: "send",
      dst_group_id: "g_b",
      dst_to: ["worker"],
    };
    delete event._obligation_status;
    await act(async () => {
      useGroupStore.setState({ actors: [workerActor({ title: "Worker Title" })] });
      useGroupStore.getState().setEvents([event], "g_a");
      useModalStore.getState().setRecipientsModal("evt-send-1");
    });

    expect(latestRecipientsProps().toLabel).toBe("worker");
  });
});
