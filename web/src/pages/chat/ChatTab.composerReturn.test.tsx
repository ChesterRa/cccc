// @vitest-environment happy-dom
import { act, createRef, type ReactNode, type RefObject } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor, PresentationMessageRef, VoiceDocumentMessageRef } from "../../types";
import type { useChatTab } from "../../hooks/useChatTab";
import { PendingSummaryContext } from "../../features/pendingReplies/context";
import type { Summary } from "../../features/pendingReplies/usePendingSummary";
import type { VirtualMessageListProps } from "../../components/virtualMessageList/types";
import { EMPTY_CHAT_BUCKET } from "../../stores/groupStoreCore";

const captured = vi.hoisted(() => ({
  onViewContext: undefined as VirtualMessageListProps["onViewContext"],
  viewMessageContext: vi.fn<(id: string) => void>(),
  onAttachPath: null as ((path: string) => void) | null,
  onQuoteInChat: null as
    | ((payload: { slotId: string; ref?: PresentationMessageRef | null }) => void)
    | null,
  onQuoteVoiceDocumentRef: null as ((ref: VoiceDocumentMessageRef) => void) | null,
  setComposerText: vi.fn(),
  setQuotedPresentationRef: vi.fn(),
  setQuotedVoiceDocumentRef: vi.fn(),
  setDestGroupId: vi.fn(),
  notificationOffer: vi.fn(() => ({ visible: false, dismiss: vi.fn() })),
  touch: false,
  shortTouch: false,
  composerFiles: [] as File[],
  composerGroupSettled: true,
  emptyGroup: false,
  needsStart: false,
  keepExpanded: false,
  composerState: null as { current: { groupId: string; compact: boolean } } | null,
}));

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../components/VirtualMessageList", () => ({
  VirtualMessageList: ({
    replyAttentionByEventId,
    onViewContext,
  }: Pick<VirtualMessageListProps, "replyAttentionByEventId" | "onViewContext">) => {
    captured.onViewContext = onViewContext;
    const mark = replyAttentionByEventId?.get("first");
    return (mark?.startup ?? mark?.confirmations)?.map(({ id, open }) => (
      <button key={id} data-test-bubble={id} onClick={open} />
    ));
  },
}));
vi.mock("../../components/messageBubble/AttachmentLightbox", () => ({
  AttachmentLightbox: () => null,
}));
vi.mock("./GroupWorkArea", () => ({
  GroupWorkArea: ({
    children,
    sidePanelControls,
    composerState,
  }: {
    children?: ReactNode;
    sidePanelControls?: ReactNode;
    composerState?: { current: { groupId: string; compact: boolean } };
  }) => {
    captured.composerState = composerState ?? null;
    return (
      <div>
        {sidePanelControls}
        {children}
      </div>
    );
  },
}));
vi.mock("./RuntimeDock", () => ({
  RuntimeDock: ({ onOpenRuntimeActor }: { onOpenRuntimeActor: (actorId: string) => void }) => (
    <button data-test-dock onClick={() => onOpenRuntimeActor("actor-2")}>
      dock
    </button>
  ),
}));
vi.mock("../../components/MessageSearch", () => ({ MessageSearch: () => null }));
vi.mock("./ChatFilterTabs", () => ({ ChatFilterTabs: () => null }));
vi.mock("./ChatSenderFilter", () => ({ ChatSenderFilter: () => null }));
vi.mock("./ComposerFailedSends", () => ({ ComposerFailedSends: () => null }));
vi.mock("./QuickAddAgents", () => ({ QuickAddAgents: () => null }));
vi.mock("../../components/layout/ResizableSidePanel", () => ({
  ResizableSidePanel: ({
    children,
  }: {
    children: (args: { compact: boolean; toggleCompact: () => void }) => ReactNode;
  }) => <div>{children({ compact: false, toggleCompact: () => undefined })}</div>,
}));
vi.mock("../../components/resourcePanel/ResourcePanel", () => ({
  ResourcePanel: ({
    groupId,
    onAttachPath,
    onCollapse,
    presentation,
  }: {
    groupId: string;
    onAttachPath?: (path: string) => void;
    onCollapse?: () => void;
    presentation?: {
      handlers?: {
        onQuoteInChat?: (payload: { slotId: string; ref?: PresentationMessageRef | null }) => void;
      };
    };
  }) => {
    captured.onAttachPath = onAttachPath ?? null;
    captured.onQuoteInChat = presentation?.handlers?.onQuoteInChat ?? null;
    return (
      <button
        type="button"
        data-test-close-resources
        onClick={() => {
          onCollapse?.();
          useResourcePanelStore.getState().setOpen(groupId, false);
        }}
      >
        Close resources
      </button>
    );
  },
}));
vi.mock("../../components/workspace/WorkspaceFilesPanel", () => ({
  WorkspaceFilesPanel: ({ onClose }: { onClose: () => void }) => (
    <button type="button" data-test-close-files onClick={onClose}>
      Close files
    </button>
  ),
}));
vi.mock("../../components/presentation/PresentationRail", () => ({
  PresentationRail: ({ onClose }: { onClose: () => void }) => (
    <button type="button" data-test-close-presentation onClick={onClose}>
      Close presentation
    </button>
  ),
}));
vi.mock("./ChatComposer", () => ({
  ChatComposer: ({
    composerRef,
    onQuoteVoiceDocumentRef,
    onCompactChange,
    selectedGroupId,
    keepExpanded,
  }: {
    composerRef: RefObject<HTMLTextAreaElement | null>;
    onQuoteVoiceDocumentRef?: (ref: VoiceDocumentMessageRef) => void;
    onCompactChange?: (state: { groupId: string; compact: boolean }) => void;
    selectedGroupId: string;
    keepExpanded?: boolean;
  }) => {
    captured.onQuoteVoiceDocumentRef = onQuoteVoiceDocumentRef ?? null;
    captured.keepExpanded = Boolean(keepExpanded);
    // A desktop composer is never the collapsed row, and says so as it renders.
    onCompactChange?.({ groupId: selectedGroupId, compact: false });
    return <textarea ref={composerRef} data-test-composer />;
  },
}));
type UseChatTabResult = ReturnType<typeof useChatTab>;

function createMockUseChatTabResult(): UseChatTabResult {
  return {
    chatMessages: [],
    suggestionSourceMessages: [],
    liveWorkEvents: [],
    hasAnyChatMessages: false,
    chatFilter: "all",
    setChatFilter: vi.fn(),
    chatSenderFilter: [],
    setChatSenderFilter: vi.fn(),
    senderHistoryError: "",
    retrySenderHistory: vi.fn(),
    pinnedActive: false,
    attachmentsActive: false,
    loadedEvents: [],
    pinnedError: false,
    pinnedUnavailable: [],
    retryPinned: vi.fn(),
    pinnedTabOffered: false,
    taskView: null,
    prefixOnlyDraft: false,
    taskViewLoading: false,
    taskViewError: false,
    taskViewTruncated: false,
    taskViewContextIncomplete: false,
    retryTaskView: vi.fn(),
    toggleMessagePin: undefined,
    viewMessageContext: captured.viewMessageContext,
    chatViewKey: "all",
    chatWindowProps: null,
    chatInitialScrollTargetId: undefined,
    chatInitialScrollAnchorId: undefined,
    chatInitialScrollAnchorOffsetPx: undefined,
    chatInitialScrollOffsetPx: undefined,
    chatInitialScrollHighlight: false,
    chatHighlightEventId: undefined,
    liveJumpActive: false,
    highlightVisibleMessageRef: { current: null },
    inChatWindow: false,
    isLoadingHistory: false,
    hasMoreHistory: false,
    userHistoryCursor: undefined,
    loadMoreHistory: undefined,
    chatEmptyState: captured.emptyGroup ? "business_empty" : "ready",
    busy: "",
    sendInFlight: false,
    uploadInFlight: false,
    stopUploadWaiting: vi.fn(),
    showScrollButton: false,
    chatUnreadCount: 0,
    sendScrollRequest: null,
    consumeSendScrollRequest: vi.fn(),
    showSetupCard: captured.needsStart,
    needsScope: false,
    needsActors: false,
    needsStart: captured.needsStart,
    needsNativeResume: false,
    nativeResumeActorId: "",
    hasForeman: false,
    setComposerText: captured.setComposerText,
    composerGroupMentionTokens: [],
    setComposerGroupMentionTokens: vi.fn(),
    composerAgentMentionTokens: [],
    setComposerAgentMentionTokens: vi.fn(),
    composerFiles: captured.composerFiles,
    setComposerFiles: vi.fn(),
    removeComposerFile: vi.fn(),
    replyTarget: null,
    quotedPresentationRef: null,
    quotedVoiceDocumentRef: null,
    cancelReply: vi.fn(),
    clearQuotedPresentationRef: vi.fn(),
    setQuotedVoiceDocumentRef: captured.setQuotedVoiceDocumentRef,
    clearQuotedVoiceDocumentRef: vi.fn(),
    toTokens: [],
    unavailableRecipients: [],
    toggleRecipient: vi.fn(),
    clearRecipients: vi.fn(),
    messageMode: "send",
    setMessageMode: vi.fn(),
    destGroupId: "g1",
    setDestGroupId: captured.setDestGroupId,
    composerGroupSettled: captured.composerGroupSettled,
    composerRouteGroups: [],
    mentionSuggestions: [],
    connectMentionStatus: undefined,
    agentStates: [],
    taskById: new Map(),
    sendMessage: vi.fn(),
    slashCommands: [],
    copyMessageLink: vi.fn(),
    startReply: vi.fn(),
    showRecipients: vi.fn(),
    relayMessage: vi.fn(),
    openSourceMessage: vi.fn(),
    exitChatWindow: vi.fn(),
    returnToLatest: vi.fn(),
    restoreChatPlace: vi.fn(),
    handleScrollButtonClick: vi.fn(),
    returnToLatestByButton: vi.fn(),
    handleScrollChange: vi.fn(),
    onContextReady: vi.fn(),
    onReachedContextEnd: vi.fn(),
    onLoadNewerContext: vi.fn(),
    handleScrollSnapshot: vi.fn(),
    addAgent: vi.fn(),
  };
}

vi.mock("../../hooks/useChatTab", () => ({ useChatTab: () => createMockUseChatTabResult() }));
vi.mock("../../components/workspace/useWorkspaceFiles", () => ({
  useWorkspaceFiles: () => ({
    mode: "files",
    setMode: vi.fn(),
    scopeKey: "s1",
    scopeUrl: "/repo",
    openFile: vi.fn(),
    changes: { selection: null },
  }),
}));
vi.mock("../../features/pendingReplies/useLivePendingStatuses", () => ({
  useLivePendingStatuses: () => ({}),
}));
vi.mock("../../features/pushNotifications/useNotificationPromptOffer", () => ({
  useNotificationPromptOffer: captured.notificationOffer,
}));
vi.mock("../../features/pins/pinStore", () => ({ usePinnedIds: () => new Set<string>() }));
vi.mock("../../features/quickReplies/templateStore", () => ({
  usePreloadQuickReplyTemplates: () => undefined,
}));
vi.mock("../../hooks/useShortTouchViewport", () => ({
  useShortTouchViewport: () => captured.shortTouch,
}));
vi.mock("../../hooks/useMediaQuery", () => ({ useMediaQuery: () => captured.touch }));
vi.mock("../../hooks/useMobileReadingChrome", () => ({
  useMobileReadingChrome: () => ({
    hidden: false,
    overlay: false,
    onFocusCapture: vi.fn(),
    onScroll: vi.fn(),
  }),
}));
vi.mock("../../hooks/useKeepInlineReplyVisible", () => ({
  useKeepInlineReplyVisible: () => undefined,
}));
vi.mock("./useRuntimeDockWorkCards", () => ({ useRuntimeDockWorkCards: () => [] }));
vi.mock("./useWorkspaceTabChoice", () => ({ useWorkspaceTabChoice: () => vi.fn() }));

import { ChatTab } from "./ChatTab";
import { useComposerStore, useGroupStore, useUIStore } from "../../stores";
import { useModalStore } from "../../stores/useModalStore";
import { useResourcePanelStore } from "../../stores/useResourcePanelStore";

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

describe("ChatTab returns from terminals view when external actions populate the composer", () => {
  let host: HTMLDivElement;
  let root: Root;
  let composerRef: RefObject<HTMLTextAreaElement | null>;
  let header: HTMLElement;
  let renderChat: (
    summaries?: Record<string, Summary>,
    runtimeActors?: Actor[],
    screen?: {
      isSmallScreen: boolean;
      readOnly?: boolean;
      selectedGroupRuntimeStatus?: { lifecycle_state: string };
    },
  ) => Promise<void>;

  beforeEach(async () => {
    vi.useFakeTimers();
    captured.onAttachPath = null;
    captured.onQuoteInChat = null;
    captured.onQuoteVoiceDocumentRef = null;
    captured.setComposerText.mockReset();
    captured.setQuotedPresentationRef.mockReset();
    captured.setQuotedVoiceDocumentRef.mockReset();
    captured.setDestGroupId.mockReset();
    captured.notificationOffer.mockClear();
    captured.touch = false;
    captured.shortTouch = false;
    captured.composerFiles = [];
    captured.composerGroupSettled = true;
    captured.emptyGroup = false;
    captured.needsStart = false;

    host = document.createElement("div");
    document.body.append(host);
    header = document.createElement("header");
    const workControlsHost = document.createElement("div");
    header.append(workControlsHost);
    host.before(header);
    root = createRoot(host);
    composerRef = createRef<HTMLTextAreaElement>();

    useGroupStore.setState({
      groupDoc: {
        group_id: "g1",
        title: "Group One",
        scopes: [{ scope_key: "s1", url: "/repo" }],
        active_scope_key: "s1",
      },
      groupPresentation: {
        v: 1,
        slots: [
          {
            slot_id: "slot-1",
            index: 1,
            card: {
              slot_id: "slot-1",
              title: "Architecture",
              card_type: "markdown",
              published_by: "user",
              published_at: "2026-11-27T00:00:00Z",
              content: { markdown: "# Plan" },
            },
          },
        ],
      },
    });
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    useResourcePanelStore.getState().setOpen("g1", true);

    renderChat = async (summaries, runtimeActors = [], screen = { isSmallScreen: false }) => {
      await act(async () => {
        root.render(
          <PendingSummaryContext.Provider
            value={summaries ? { summaries, refresh: vi.fn() } : null}
          >
            <ChatTab
              isDark={false}
              {...screen}
              selectedGroupId="g1"
              selectedGroupRunning={!captured.needsStart}
              selectedGroupActorsHydrating={false}
              selectedGroupActorStatusProvisional={false}
              groupLabelById={{ g1: "Group One" }}
              actors={[]}
              runtimeActors={runtimeActors}
              renderRuntimeActor={() => <div />}
              recipientActors={[]}
              scrollRef={{ current: null }}
              composerRef={composerRef}
              workControlsHost={workControlsHost}
              fileInputRef={{ current: null }}
              appendComposerFiles={vi.fn()}
              onStartGroup={vi.fn()}
              showMentionMenu={false}
              setShowMentionMenu={vi.fn()}
              mentionSelectedIndex={0}
              setMentionSelectedIndex={vi.fn()}
              setMentionFilter={vi.fn()}
              setMentionKind={vi.fn()}
              setMentionActorScope={vi.fn()}
              setMentionTargetGroupId={vi.fn()}
            />
          </PendingSummaryContext.Provider>,
        );
        await Promise.resolve();
      });
    };
    await renderChat();
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    header.remove();
    useUIStore.getState().setGroupWorkView("g1", "messages");
    useUIStore.getState().setChatFilesPanelOpen("g1", false);
    useUIStore.getState().setChatPresentationDockOpen("g1", false);
    useResourcePanelStore.getState().setOpen("g1", false);
    useComposerStore.setState({
      destGroupId: "g1",
      quotedPresentationRef: null,
      quotedVoiceDocumentRef: null,
    });
    vi.useRealTimers();
  });

  it("hides the composer in the terminals view until its key opens it", async () => {
    const slot = () => host.querySelector<HTMLElement>("[data-work-view-composer]")!;
    const toggle = () => host.querySelector<HTMLButtonElement>("[data-terminal-composer-toggle]")!;
    // Without a member bar there is no key to open it with, so it stays in view.
    expect(host.querySelector("[data-terminal-composer-toggle]")).toBeNull();
    expect(slot().dataset.workViewComposerHidden).toBeUndefined();
    await renderChat(undefined, [{ id: "actor-2" } as Actor]);
    // Hidden at first; the terminal grid counts a hidden composer as collapsed.
    expect(slot().dataset.workViewComposerHidden).toBe("true");
    expect(captured.composerState?.current.compact).toBe(true);
    expect(toggle().textContent).toBe("terminalComposer.open");
    expect(toggle().getAttribute("aria-expanded")).toBe("false");
    // Its key opens it, and the grid sees the expansion that keeps its page.
    await act(async () => toggle().click());
    expect(slot().dataset.workViewComposerHidden).toBeUndefined();
    expect(toggle().textContent).toBe("terminalComposer.close");
    expect(captured.composerState?.current.compact).toBe(false);
    // Opened, it stays whole even where an idle composer would shrink (phones).
    expect(captured.keepExpanded).toBe(true);
    // Closed with a draft, it hides and the key shows that something waits.
    await act(async () => useComposerStore.setState({ composerText: "half a message" }));
    await act(async () => toggle().click());
    expect(slot().dataset.workViewComposerHidden).toBe("true");
    expect(toggle().querySelector("[data-terminal-composer-waiting]")).not.toBeNull();
    expect(captured.keepExpanded).toBe(false);
    // A new attachment opens it to show what arrived.
    captured.composerFiles = [new File(["x"], "notes.txt", { type: "text/plain" })];
    await renderChat(undefined, [{ id: "actor-2" } as Actor]);
    expect(slot().dataset.workViewComposerHidden).toBeUndefined();
    await act(async () => useComposerStore.setState({ composerText: "" }));
  });

  it("loads a Group's saved attachment without opening the composer, and opens it for a new one", async () => {
    const slot = () => host.querySelector<HTMLElement>("[data-work-view-composer]")!;
    const members = [{ id: "actor-2" } as Actor];
    const saved = new File(["a"], "saved.txt", { type: "text/plain" });
    // The Group's draft is still loading when its saved attachment appears.
    captured.composerGroupSettled = false;
    captured.composerFiles = [saved];
    await renderChat(undefined, members);
    captured.composerGroupSettled = true;
    await renderChat(undefined, members);
    expect(slot().dataset.workViewComposerHidden).toBe("true");
    // Once settled, a new attachment opens it.
    captured.composerFiles = [saved, new File(["b"], "new.txt", { type: "text/plain" })];
    await renderChat(undefined, members);
    expect(slot().dataset.workViewComposerHidden).toBeUndefined();
  });

  it("offers notifications from this Group's pending summary even without a pending filter", async () => {
    const previous = useUIStore.getState().showPendingPrompts;
    const summaries = { g1: { state: "fresh" as const, pending: 2 } };
    try {
      await act(async () => useUIStore.setState({ showPendingPrompts: true }));
      await renderChat({ g2: summaries.g1 });
      expect(captured.notificationOffer).toHaveBeenLastCalledWith(false);
      await renderChat(summaries);
      expect(captured.notificationOffer).toHaveBeenLastCalledWith(true);
      await act(async () => useUIStore.setState({ showPendingPrompts: false }));
      expect(captured.notificationOffer).toHaveBeenLastCalledWith(false);
    } finally {
      await act(async () => useUIStore.setState({ showPendingPrompts: previous }));
    }
  });

  it("offers early in a phone chat but not on a narrow desktop, a terminal or a read-only page", async () => {
    const phone = { isSmallScreen: true };
    useUIStore.getState().setGroupWorkView("g1", "messages");
    await renderChat({}, [], phone);
    expect(captured.notificationOffer).toHaveBeenLastCalledWith(false);
    captured.touch = true;
    await renderChat({}, [], phone);
    expect(captured.notificationOffer).toHaveBeenLastCalledWith(true);
    await renderChat({}, [], { ...phone, readOnly: true });
    expect(captured.notificationOffer).toHaveBeenLastCalledWith(false);
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await renderChat({}, [], phone);
    expect(captured.notificationOffer).toHaveBeenLastCalledWith(false);
  });

  it("lets an unfiltered quote cancel only the context read it started", async () => {
    useUIStore.getState().setGroupWorkView("g1", "messages");
    await renderChat();
    const initial = useGroupStore.getState().chatByGroup;
    const pending = (requestId: number) =>
      useGroupStore.setState({
        chatByGroup: {
          g1: {
            ...EMPTY_CHAT_BUCKET,
            chatWindowPending: { requestId, mode: "peek", centerEventId: "original", local: false },
          },
        },
      });
    try {
      captured.viewMessageContext.mockImplementationOnce(() => pending(1));
      act(() => {
        const cancel = captured.onViewContext?.("original");
        expect(cancel).toBeTypeOf("function");
        pending(2);
        cancel?.();
      });
      expect(useGroupStore.getState().chatByGroup.g1.chatWindowPending?.requestId).toBe(2);
    } finally {
      act(() => useGroupStore.setState({ chatByGroup: initial }));
    }
  });

  it("keeps the dock below the empty Group's actions, then floats it over the timeline", async () => {
    const members = [{ id: "codex-1" } as Actor];
    useUIStore.getState().setGroupWorkView("g1", "messages");
    captured.emptyGroup = true;
    await renderChat(undefined, members);
    const dock = () => host.querySelector("[data-chat-bottom-row]");
    expect(dock()?.querySelector("[data-test-dock]")).toBeTruthy();
    expect(dock()?.hasAttribute("data-floating")).toBe(false);

    captured.emptyGroup = false;
    await renderChat(undefined, members);
    expect(dock()?.hasAttribute("data-floating")).toBe(true);
  });

  it("keeps a reported startup wait on the member alone, until this terminal is ready", async () => {
    useUIStore.getState().setGroupWorkView("g1", "messages");
    const actor: Actor = {
      id: "worker",
      created_at: "2026-01-01T00:00:00Z",
      running: true,
      effective_working_reason: "pty_running_state_unknown",
      runtime_startup_input: { generation: "one" },
      terminal_program_status: {
        state: "blocked",
        waiting_for: "permission",
        session_started_at: "one",
        revision: 1,
      },
    };
    const notice = () =>
      host.querySelector("[data-chat-member-dock] [data-member-terminal=worker]");
    const bubble = () => host.querySelector("[data-test-bubble=worker]");
    const receipt = {
      replied: false,
      reply_requested: false,
      cancelled: false,
      delivery_state: "failed",
      waiting_reason: "not_submitted",
    } as const;
    const original = useGroupStore.getState().chatByGroup;
    await act(async () => {
      useGroupStore
        .getState()
        .setEvents(
          [
            {
              id: "first",
              ts: "2026-01-02T00:00:00Z",
              kind: "chat.message",
              group_id: "g1",
              by: "user",
              data: { text: "Check", message_mode: "send", to: ["worker"] },
              _obligation_status: { worker: receipt },
            },
          ],
          "g1",
        );
    });
    await renderChat(undefined, [actor]);
    expect(notice()?.textContent).toBe("memberTerminalPermission");
    expect(bubble()).toBeNull();
    captured.shortTouch = true;
    await renderChat({}, [actor]);
    expect(captured.notificationOffer).toHaveBeenLastCalledWith(false);
    await renderChat(undefined, [actor], { isSmallScreen: true, readOnly: true });
    expect(notice()).toBeNull();
    await renderChat(undefined, [{ ...actor, terminal_program_status: undefined }]);
    expect(notice()).toBeNull();
    expect(bubble()).not.toBeNull();
    await renderChat({}, [{ ...actor, runtime_startup_input: null }]);
    expect(captured.notificationOffer).toHaveBeenLastCalledWith(true);
    expect(notice()).toBeNull();
    expect(bubble()).toBeNull();
    await act(async () => {
      useGroupStore.setState({ chatByGroup: original });
    });
  });

  it("opens an unfinished start from the empty chat or its waiting message, only while current", async () => {
    const actor: Actor = {
      id: "worker",
      created_at: "2026-01-01T00:00:00Z",
      runtime: "claude",
      running: false,
      runtime_confirmation_paused: true,
    };
    const original = useGroupStore.getState();
    const notice = () =>
      host.querySelector<HTMLButtonElement>("[data-setup-step] [data-member-terminal=worker]");
    const bubble = () => host.querySelector<HTMLButtonElement>("[data-test-bubble=worker]");
    const clear = () => {
      useUIStore.getState().setGroupWorkView("g1", "messages");
      useUIStore.setState({ terminalReveal: null });
    };
    try {
      await import("./SetupChecklist");
      captured.emptyGroup = captured.needsStart = true;
      await act(async () => {
        clear();
        useGroupStore.setState({
          selectedGroupId: "g1",
          selectedGroupActorsHydrating: false,
          selectedGroupActorStatusProvisional: false,
          actors: [actor],
        });
      });
      const expectHidden = async () => {
        for (const state of ["paused", "stopped"]) {
          await renderChat(undefined, [actor], {
            isSmallScreen: false,
            selectedGroupRuntimeStatus: { lifecycle_state: state },
          });
          expect(notice() ?? bubble()).toBeNull();
        }
        await renderChat(undefined, [actor], { isSmallScreen: true, readOnly: true });
        expect(notice() ?? bubble()).toBeNull();
        await renderChat(undefined, [{ ...actor, runtime_confirmation_paused: false }]);
        expect(notice() ?? bubble()).toBeNull();
      };
      await expectHidden();
      await renderChat(undefined, [actor]);
      expect(notice()?.textContent).toBe("memberStartupPaused");
      await act(async () => notice()!.click());
      expect(useUIStore.getState().terminalReveal).toMatchObject({
        groupId: "g1",
        actorId: "worker",
      });
      captured.emptyGroup = false;
      await act(async () => {
        clear();
        useGroupStore
          .getState()
          .setEvents(
            [
              {
                id: "first",
                ts: "2026-01-02T00:00:00Z",
                kind: "chat.message",
                by: "user",
                group_id: "g1",
                data: { text: "Check", message_mode: "send", to: ["worker"] },
                _obligation_status: {
                  worker: {
                    delivery_state: "",
                    waiting_reason: "group_paused",
                    replied: false,
                    reply_requested: false,
                    cancelled: false,
                  },
                },
              },
            ],
            "g1",
          );
      });
      await expectHidden();
      await renderChat(undefined, [actor]);
      expect(notice()).toBeNull();
      expect(bubble()).not.toBeNull();
      await act(async () => {
        useGroupStore.setState({ actors: [{ ...actor, running: true }] });
        bubble()!.click();
      });
      expect(useUIStore.getState().terminalReveal).toBeNull();
      await act(async () => {
        useGroupStore.setState({ actors: [actor] });
        bubble()!.click();
      });
      expect(useUIStore.getState().terminalReveal).toMatchObject({
        groupId: "g1",
        actorId: "worker",
      });
    } finally {
      await act(async () => {
        clear();
        useGroupStore.setState(original);
      });
    }
  });

  it("shows a member through the same reveal from the bar under the messages and the terminals", async () => {
    await renderChat(undefined, [{ id: "actor-2" } as Actor]);
    for (const view of ["messages", "terminals"] as const) {
      await act(async () => {
        useUIStore.getState().setGroupWorkView("g1", view);
        useUIStore.setState({ terminalReveal: null });
      });
      const dock = host.querySelector<HTMLButtonElement>("[data-test-dock]");
      expect(dock).not.toBeNull();
      await act(async () => dock!.click());
      expect(useUIStore.getState().terminalReveal).toMatchObject({
        groupId: "g1",
        actorId: "actor-2",
      });
      expect(useUIStore.getState().chatSessions.g1.workView).toBe("terminals");
    }
  });

  it("switches to messages and focuses the composer when attaching a workspace path from terminals view", async () => {
    const slot = () => host.querySelector<HTMLElement>("[data-work-view-composer]")!;
    expect(slot().dataset.workViewComposer).toBe("terminals");
    expect(captured.onAttachPath).not.toBeNull();

    await act(async () => {
      captured.onAttachPath!("src/app.ts");
    });
    await act(async () => {
      vi.runAllTimers();
    });

    expect(useUIStore.getState().chatSessions.g1?.workView).toBe("messages");
    expect(slot().dataset.workViewComposer).toBe("messages");
    expect(slot().hasAttribute("inert")).toBe(false);
    expect(document.activeElement).toBe(composerRef.current);
    expect(captured.setComposerText).toHaveBeenCalledOnce();
  });

  it("switches to messages and focuses the composer when quoting a presentation slot from terminals view", async () => {
    const slot = () => host.querySelector<HTMLElement>("[data-work-view-composer]")!;
    expect(slot().dataset.workViewComposer).toBe("terminals");
    expect(captured.onQuoteInChat).not.toBeNull();

    await act(async () => {
      captured.onQuoteInChat!({ slotId: "slot-1" });
    });
    await act(async () => {
      vi.runAllTimers();
    });

    expect(useUIStore.getState().chatSessions.g1?.workView).toBe("messages");
    expect(slot().dataset.workViewComposer).toBe("messages");
    expect(document.activeElement).toBe(composerRef.current);
    expect(useComposerStore.getState().quotedPresentationRef?.slot_id).toBe("slot-1");
  });

  it("switches to messages and focuses the composer when quoting a voice document from terminals view", async () => {
    const slot = () => host.querySelector<HTMLElement>("[data-work-view-composer]")!;
    expect(slot().dataset.workViewComposer).toBe("terminals");
    expect(captured.onQuoteVoiceDocumentRef).not.toBeNull();

    await act(async () => {
      captured.onQuoteVoiceDocumentRef!({
        kind: "voice_document_ref",
        group_id: "g1",
        document_path: "voice/notes.md",
        title: "Notes",
      });
    });
    await act(async () => {
      vi.runAllTimers();
    });

    expect(useUIStore.getState().chatSessions.g1?.workView).toBe("messages");
    expect(slot().dataset.workViewComposer).toBe("messages");
    expect(document.activeElement).toBe(composerRef.current);
    expect(captured.setQuotedVoiceDocumentRef).toHaveBeenCalledOnce();
  });

  it("returns focus to the surviving toggle when closing a desktop side panel from within it", async () => {
    const resourcesToggle = host.querySelector<HTMLButtonElement>("[data-resource-panel-toggle]")!;
    const collapseResources = host.querySelector<HTMLButtonElement>("[data-test-close-resources]")!;
    await act(async () => {
      collapseResources.focus();
      collapseResources.click();
    });
    expect(resourcesToggle.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(resourcesToggle);

    const filesToggle = host.querySelector<HTMLButtonElement>("[data-workspace-files-toggle]")!;
    await act(async () => filesToggle.click());
    const closeFiles = host.querySelector<HTMLButtonElement>("[data-test-close-files]")!;
    await act(async () => {
      closeFiles.focus();
      closeFiles.click();
    });
    expect(filesToggle.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(filesToggle);

    const presentationToggle = host.querySelector<HTMLButtonElement>(
      "[data-group-presentation-trigger]",
    )!;
    await act(async () => presentationToggle.click());
    const closePresentation = host.querySelector<HTMLButtonElement>(
      "[data-test-close-presentation]",
    )!;
    await act(async () => {
      closePresentation.focus();
      closePresentation.click();
    });
    expect(presentationToggle.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(presentationToggle);
  });

  it.each([true, false])(
    "returns focus to the available search entry (direct: %s)",
    async (direct) => {
      const search = document.createElement("button");
      search.dataset.messageSearchTrigger = "";
      const menu = document.createElement("button");
      menu.dataset.groupHeaderMenu = "";
      header.append(search, menu);
      search.hidden = !direct;
      menu.hidden = direct;
      const trigger = direct ? search : menu;
      trigger.style.visibility = "visible";
      const rects = [new DOMRect(0, 0, 36, 36)];
      vi.spyOn(trigger, "getClientRects").mockReturnValue(
        Object.assign(rects, { item: (index: number) => rects[index] ?? null }),
      );
      await act(async () => useModalStore.getState().openModal("search"));
      await act(async () => useModalStore.getState().closeModal("search"));
      expect(document.activeElement).toBe(trigger);
    },
  );
});
