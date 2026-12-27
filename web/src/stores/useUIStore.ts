// UI state store (tabs, sidebar, toasts, etc.).
import { commandInError } from "../utils/commandError";
import { create } from "zustand";
import type { VoiceSecretaryCaptureMode } from "../pages/chat/voice-secretary/voiceSecretaryTypes";
import {
  clampComposerHeight,
  loadComposerHeight,
  saveComposerHeight,
} from "../utils/composerHeight";
import { clampSidePanelWidth, SIDE_PANEL_DEFAULT_WIDTH } from "../utils/sidePanelLayout";

export const SIDEBAR_COLLAPSED_WIDTH = 60;
export const SIDEBAR_DEFAULT_WIDTH = 248;
export const SIDEBAR_MIN_WIDTH = 200;
export const SIDEBAR_MAX_WIDTH = 360;
export const SIDEBAR_MAX_VIEWPORT_PERCENT = 34;

export interface UINotice {
  message: string;
  actionLabel?: string;
  onAction?: () => void;
  /** This retry keeps a notification target that a page reload would lose. */
  retriesGroupList?: boolean;
  /** Show with the composer for this Group. */
  composerGroupId?: string;
  /** An actionable notice stays until dismissed unless it has its own lifetime, like an undo. */
  durationMs?: number;
}

export type ChatFilter = "all" | "user" | "pinned" | "attachments";
/** Empty means unrestricted; entries are concrete event.by identities. */
export type ChatSenderFilter = string[];

function normalizeChatSenderFilter(value: unknown): ChatSenderFilter {
  // Retain saved person selections from the previous single-choice UI.
  const values = Array.isArray(value)
    ? value
    : value === "user"
      ? ["user"]
      : typeof value === "string" && value.startsWith("actor:")
        ? [value.slice(6)]
        : [];
  return [
    ...new Set(
      values
        .filter((id): id is string => typeof id === "string" && !!id.trim())
        .map((id) => id.trim()),
    ),
  ].sort();
}
export type ChatFollowMode = "follow" | "detached";
export const CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION = 1;

/** A message on screen when a snapshot was taken, with its offset as for anchorId. */
export interface ChatVisibleMessage {
  id: string;
  offsetPx: number;
}

export interface ChatScrollSnapshot {
  coordinateVersion: typeof CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION;
  mode: ChatFollowMode;
  anchorId: string;
  offsetPx: number;
  scrollTop?: number;
  updatedAt: number;
  /** The filtered view that took the snapshot; another view restores by focus instead. */
  viewKey?: string;
  /** The message being read (last touched, else mid-list) and its offset, as for anchorId. */
  focusId?: string;
  focusOffsetPx?: number;
  /** The messages on screen, the one being read first. Another view keeps the first it shows.
   * A follow snapshot carries only a message the reader touched. */
  visible?: ChatVisibleMessage[];
}

export type GroupWorkView = "messages" | "terminals";
/** Which full-screen surface a phone shows for the selected group. */
export type MobileSurface = "messages" | "presentation" | "files";
const MOBILE_SURFACES: MobileSurface[] = ["messages", "presentation", "files"];

export interface ChatSessionState {
  voiceCaptureMode: VoiceSecretaryCaptureMode;
  voicePromptAutoRefine: boolean;
  /** Empty means follow the instance recognition-language default. */
  voiceRecognitionLanguage: string;
  workView: GroupWorkView;
  terminalPage: number;
  showScrollButton: boolean;
  chatUnreadCount: number;
  chatFilter: ChatFilter;
  chatSenderFilter: ChatSenderFilter;
  scrollSnapshot: ChatScrollSnapshot | null;
  mobileSurface: MobileSurface;
  presentationDockOpen: boolean;
  filesPanelOpen: boolean;
  sidePanelWidth: number;
  presentationCompact: boolean;
}

const DEFAULT_CHAT_SESSION: ChatSessionState = {
  voiceCaptureMode: "prompt",
  voicePromptAutoRefine: false,
  voiceRecognitionLanguage: "",
  workView: "messages",
  terminalPage: 0,
  showScrollButton: false,
  chatUnreadCount: 0,
  chatFilter: "all",
  chatSenderFilter: [],
  scrollSnapshot: null,
  mobileSurface: "messages",
  presentationDockOpen: false,
  filesPanelOpen: false,
  sidePanelWidth: SIDE_PANEL_DEFAULT_WIDTH,
  presentationCompact: true,
};

export function getChatSession(
  groupId: string | null | undefined,
  sessions: Record<string, ChatSessionState>,
): ChatSessionState {
  const gid = String(groupId || "").trim();
  if (!gid) return DEFAULT_CHAT_SESSION;
  return sessions[gid] || DEFAULT_CHAT_SESSION;
}

/** The member a sign-in refusal came from, so that member's next successful start can close it. */
export type ErrorOrigin =
  | { groupId: string; actorId: string; clientId?: never }
  | { groupId: string; clientId: string; actorId?: never };
export type TerminalReveal = { groupId: string; actorId: string; nonce: number };

interface UIState {
  // State
  activeTab: string;
  busy: string;
  errorMsg: string;
  /** Set only by showError with an origin; a new object each time, so a later error never matches. */
  errorOrigin: ErrorOrigin | null;
  notice: UINotice | null;
  isTransitioning: boolean;
  sidebarOpen: boolean;
  sidebarCollapsed: boolean; // Desktop sidebar collapsed state
  sidebarWidth: number;
  /** Counts and the filter for requests waiting for the user's answer. */
  showPendingPrompts: boolean;
  /** The list of requests from every Group is in place of the workspace; never saved. */
  pendingInboxOpen: boolean;
  isSmallScreen: boolean;
  composerHeight: number | null;
  chatSessions: Record<string, ChatSessionState>;
  actorBusy: Record<string, number>;
  webReadOnly: boolean;
  canAccessGlobalSettings: boolean | null;
  /** The current Web principal, not bootstrap access to settings. */
  isWebAdmin: boolean | null;
  /** The credential the Web server last confirmed for this browser; null when unknown. */
  webIdentityKey: string | null;
  workspaceFileViewerGroupId: string;
  /** Large views over this page; never saved across page loads. */
  chatObscuringViews: number;
  sseStatus: "connected" | "connecting" | "disconnected";
  sseError: SSEErrorDetail | null;
  /** A request to show one pane in the terminal view, waiting for the work area to place it. */
  terminalReveal: TerminalReveal | null;
  /** Counts every reveal and survives its consumption, so a late callback can tell that the
   * user has chosen a member since. Never saved across page loads. */
  terminalRevealNonce: number;

  // Actions
  setActiveTab: (tab: string) => void;
  /** Shows a member or the Group terminal in that Group's terminal view: the view switches at
   * once, and the work area turns to the pane's page and highlights it once it has a layout. */
  revealTerminal: (groupId: string, actorId: string) => void;
  /** Ends the request with this nonce, once placed or found to have no pane. */
  clearTerminalReveal: (nonce: number) => void;
  setBusy: (busy: string) => void;
  changeActorBusy: (groupId: string, actorId: string, delta: 1 | -1) => void;
  setError: (msg: string) => void;
  showError: (msg: string, origin?: ErrorOrigin) => void;
  dismissError: () => void;
  showNotice: (notice: UINotice) => void;
  dismissNotice: (expected?: UINotice) => void;
  setTransitioning: (v: boolean) => void;
  setSidebarOpen: (v: boolean) => void;
  setSidebarCollapsed: (v: boolean) => void;
  setSidebarWidth: (v: number) => void;
  setShowPendingPrompts: (v: boolean) => void;
  setPendingInboxOpen: (v: boolean) => void;
  toggleSidebarCollapsed: () => void;
  setShowScrollButton: (groupId: string, v: boolean) => void;
  setChatUnreadCount: (groupId: string, v: number) => void;
  incrementChatUnread: (groupId: string) => void;
  setSmallScreen: (v: boolean) => void;
  setChatSidePanelLayout: (groupId: string, layout: { width?: number; compact?: boolean }) => void;
  setComposerHeight: (v: number | null) => void;
  setChatFilter: (groupId: string, v: ChatFilter) => void;
  setChatSenderFilter: (groupId: string, v: ChatSenderFilter) => void;
  setChatScrollSnapshot: (groupId: string, snap: ChatScrollSnapshot | null) => void;
  setGroupWorkView: (groupId: string, view: GroupWorkView) => void;
  setGroupTerminalPage: (groupId: string, page: number) => void;
  setChatMobileSurface: (groupId: string, v: MobileSurface) => void;
  setChatPresentationDockOpen: (groupId: string, v: boolean) => void;
  setChatFilesPanelOpen: (groupId: string, v: boolean) => void;
  setChatVoicePreferences: (
    groupId: string,
    patch: Partial<
      Pick<
        ChatSessionState,
        "voiceCaptureMode" | "voicePromptAutoRefine" | "voiceRecognitionLanguage"
      >
    >,
  ) => void;
  setWorkspaceFileViewerGroupId: (groupId: string) => void;
  registerChatObscuringView: () => () => void;
  setWebReadOnly: (v: boolean) => void;
  setCanAccessGlobalSettings: (v: boolean | null) => void;
  setIsWebAdmin: (v: boolean | null) => void;
  setWebIdentityKey: (v: string | null) => void;
  setSSEStatus: (v: "connected" | "connecting" | "disconnected") => void;
  setSSEError: (v: SSEErrorDetail | null) => void;
}

export interface SSEErrorDetail {
  /** The shared socket dropped, or the server closed one subscription on it. */
  cause: "socket" | "channel";
  /** When the transport will next retry (epoch ms). */
  nextRetryAt: number;
}

let errorTimeoutId: number | null = null;
let noticeTimeoutId: number | null = null;

// localStorage key for sidebar collapsed state
const SIDEBAR_COLLAPSED_KEY = "cccc-sidebar-collapsed";
const SIDEBAR_WIDTH_KEY = "cccc-sidebar-width";
const PENDING_PROMPTS_KEY = "cccc-pending-prompts";
const CHAT_SESSIONS_KEY = "cccc-chat-sessions";

/** A longer error stays longer, so its last sentence, often the fix, can still be read. */
export function errorReadingMs(message: string): number {
  return Math.min(60_000, Math.max(8_000, message.length * 100));
}

export function clampSidebarWidth(value: number): number {
  const numeric = Number(value);
  if (!Number.isFinite(numeric)) return SIDEBAR_DEFAULT_WIDTH;
  return Math.min(SIDEBAR_MAX_WIDTH, Math.max(SIDEBAR_MIN_WIDTH, Math.round(numeric)));
}

export function getSidebarWidthCssValue(value: number): string {
  const preferred = clampSidebarWidth(value);
  return `clamp(${SIDEBAR_MIN_WIDTH}px, ${preferred}px, min(${SIDEBAR_MAX_WIDTH}px, ${SIDEBAR_MAX_VIEWPORT_PERCENT}vw))`;
}

// On a phone the Group list is a drawer over the chat. A visit without a Group opens it; a page
// opened on a Group or one of its messages, as from a notification or a reload, shows that
// conversation instead.
function loadSidebarOpen(): boolean {
  try {
    return !new URLSearchParams(window.location.search).get("group")?.trim();
  } catch {
    return true;
  }
}

function loadSidebarCollapsed(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === "true";
  } catch (e) {
    console.warn("Failed to read sidebar state from localStorage:", e);
    return false;
  }
}

function saveSidebarCollapsed(collapsed: boolean): void {
  try {
    localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(collapsed));
  } catch (e) {
    console.warn("Failed to persist sidebar state to localStorage:", e);
  }
}

function loadPendingPrompts(): boolean {
  try {
    return localStorage.getItem(PENDING_PROMPTS_KEY) !== "false";
  } catch {
    return true;
  }
}

function savePendingPrompts(show: boolean): void {
  try {
    localStorage.setItem(PENDING_PROMPTS_KEY, String(show));
  } catch {
    // The choice still applies until this page is closed.
  }
}

export function loadSidebarWidth(): number {
  try {
    const raw = localStorage.getItem(SIDEBAR_WIDTH_KEY);
    if (raw === null || raw.trim() === "") return SIDEBAR_DEFAULT_WIDTH;
    return clampSidebarWidth(Number(raw));
  } catch (e) {
    console.warn("Failed to read sidebar width from localStorage:", e);
    return SIDEBAR_DEFAULT_WIDTH;
  }
}

function saveSidebarWidth(width: number): void {
  try {
    localStorage.setItem(SIDEBAR_WIDTH_KEY, String(clampSidebarWidth(width)));
  } catch (e) {
    console.warn("Failed to persist sidebar width to localStorage:", e);
  }
}

function sanitizeTerminalPage(value: unknown): number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : 0;
}

function voiceCaptureMode(value: unknown): VoiceSecretaryCaptureMode {
  return value === "document" || value === "instruction" ? value : "prompt";
}

function voiceRecognitionLanguage(value: unknown): string {
  return typeof value === "string" && value.length <= 80 ? value.trim() : "";
}

export function groupMessagesVisible(
  groupId: string,
  state: Pick<
    UIState,
    | "activeTab"
    | "chatSessions"
    | "isSmallScreen"
    | "workspaceFileViewerGroupId"
    | "chatObscuringViews"
  >,
): boolean {
  const session = getChatSession(groupId, state.chatSessions);
  return (
    state.activeTab === "chat" &&
    !state.chatObscuringViews &&
    state.workspaceFileViewerGroupId !== groupId &&
    session.workView !== "terminals" &&
    (!state.isSmallScreen || session.mobileSurface === "messages")
  );
}

function sanitizeChatSessions(value: unknown): Record<string, ChatSessionState> {
  if (!value || typeof value !== "object") return {};
  const input = value as Record<string, unknown>;
  const next: Record<string, ChatSessionState> = {};
  for (const [groupId, raw] of Object.entries(input)) {
    const gid = String(groupId || "").trim();
    if (!gid || !raw || typeof raw !== "object") continue;
    const session = raw as {
      voiceCaptureMode?: unknown;
      voicePromptAutoRefine?: unknown;
      voiceRecognitionLanguage?: unknown;
      workView?: unknown;
      terminalPage?: unknown;
      chatFilter?: unknown;
      chatSenderFilter?: unknown;
      mobileSurface?: unknown;
      presentationDockOpen?: unknown;
      filesPanelOpen?: unknown;
      sidePanelWidth?: unknown;
      presentationCompact?: unknown;
    };
    next[gid] = {
      ...DEFAULT_CHAT_SESSION,
      voiceCaptureMode: voiceCaptureMode(session.voiceCaptureMode),
      voicePromptAutoRefine: session.voicePromptAutoRefine === true,
      voiceRecognitionLanguage: voiceRecognitionLanguage(session.voiceRecognitionLanguage),
      workView: session.workView === "terminals" ? "terminals" : "messages",
      terminalPage: sanitizeTerminalPage(session.terminalPage),
      // Filters this version no longer offers, such as Mail, open as All.
      chatFilter:
        session.chatFilter === "user" ||
        session.chatFilter === "pinned" ||
        session.chatFilter === "attachments"
          ? session.chatFilter
          : "all",
      scrollSnapshot: null,
      chatSenderFilter: normalizeChatSenderFilter(session.chatSenderFilter),
      mobileSurface: MOBILE_SURFACES.includes(session.mobileSurface as MobileSurface)
        ? (session.mobileSurface as MobileSurface)
        : "messages",
      presentationDockOpen: Boolean(session.presentationDockOpen),
      filesPanelOpen: Boolean(session.filesPanelOpen),
      sidePanelWidth: clampSidePanelWidth(Number(session.sidePanelWidth)),
      presentationCompact:
        typeof session.presentationCompact === "boolean" ? session.presentationCompact : true,
    };
  }
  return next;
}

function loadChatSessions(): Record<string, ChatSessionState> {
  try {
    const raw = localStorage.getItem(CHAT_SESSIONS_KEY);
    if (!raw) return {};
    return sanitizeChatSessions(JSON.parse(raw));
  } catch (e) {
    console.warn("Failed to read chat sessions from localStorage:", e);
    return {};
  }
}

function saveChatSessions(sessions: Record<string, ChatSessionState>): void {
  try {
    const persisted = Object.fromEntries(
      Object.entries(sessions).map(([groupId, session]) => [
        groupId,
        {
          voiceCaptureMode: session.voiceCaptureMode,
          voicePromptAutoRefine: session.voicePromptAutoRefine,
          voiceRecognitionLanguage: session.voiceRecognitionLanguage,
          workView: session.workView,
          terminalPage: session.terminalPage,
          chatFilter: session.chatFilter,
          chatSenderFilter: session.chatSenderFilter,
          mobileSurface: session.mobileSurface,
          presentationDockOpen: session.presentationDockOpen,
          filesPanelOpen: session.filesPanelOpen,
          sidePanelWidth: session.sidePanelWidth,
          presentationCompact: session.presentationCompact,
        },
      ]),
    );
    localStorage.setItem(CHAT_SESSIONS_KEY, JSON.stringify(persisted));
  } catch (e) {
    console.warn("Failed to persist chat sessions to localStorage:", e);
  }
}

function updateChatSession(
  sessions: Record<string, ChatSessionState>,
  groupId: string,
  patch: Partial<ChatSessionState>,
): Record<string, ChatSessionState> {
  const gid = String(groupId || "").trim();
  if (!gid) return sessions;
  const current = sessions[gid] || DEFAULT_CHAT_SESSION;
  const changed = (Object.keys(patch) as Array<keyof ChatSessionState>).some(
    (key) => !Object.is(current[key], patch[key]),
  );
  if (!changed) return sessions;
  return { ...sessions, [gid]: { ...current, ...patch } };
}

function updateChatSessionState(
  state: UIState,
  groupId: string,
  patch: Partial<ChatSessionState>,
): UIState | Pick<UIState, "chatSessions"> {
  const chatSessions = updateChatSession(state.chatSessions, groupId, patch);
  return chatSessions === state.chatSessions ? state : { chatSessions };
}

export const useUIStore = create<UIState>((set, get) => ({
  // Initial state
  activeTab: "chat",
  busy: "",
  actorBusy: {},
  errorMsg: "",
  errorOrigin: null,
  notice: null,
  isTransitioning: false,
  sidebarOpen: loadSidebarOpen(),
  sidebarCollapsed: loadSidebarCollapsed(),
  sidebarWidth: loadSidebarWidth(),
  showPendingPrompts: loadPendingPrompts(),
  pendingInboxOpen: false,
  isSmallScreen: false,
  composerHeight: loadComposerHeight(),
  chatSessions: loadChatSessions(),
  webReadOnly: false,
  canAccessGlobalSettings: null,
  isWebAdmin: null,
  webIdentityKey: null,
  workspaceFileViewerGroupId: "",
  chatObscuringViews: 0,
  sseStatus: "disconnected" as const,
  sseError: null as SSEErrorDetail | null,
  terminalReveal: null,
  terminalRevealNonce: 0,

  // Actions
  setActiveTab: (tab) => set({ activeTab: tab }),
  // The same request from every opener: the message view's member bar, the terminal view's,
  // a confirmation or a new member. The phone shows the work area, not a side surface.
  revealTerminal: (groupId, actorId) =>
    set((state) => {
      const group = String(groupId || "").trim();
      const actor = String(actorId || "").trim();
      if (!group || !actor) return state;
      const nonce = state.terminalRevealNonce + 1;
      const chatSessions = updateChatSession(state.chatSessions, group, {
        workView: "terminals",
        mobileSurface: "messages",
      });
      if (chatSessions !== state.chatSessions) saveChatSessions(chatSessions);
      return {
        chatSessions,
        terminalReveal: { groupId: group, actorId: actor, nonce },
        terminalRevealNonce: nonce,
      };
    }),
  clearTerminalReveal: (nonce) =>
    set((state) => (state.terminalReveal?.nonce === nonce ? { terminalReveal: null } : state)),
  setBusy: (busy) => set({ busy }),
  changeActorBusy: (groupId, actorId, delta) =>
    set((state) => {
      const key = JSON.stringify([groupId, actorId]);
      const actorBusy = { ...state.actorBusy };
      const count = (actorBusy[key] || 0) + delta;
      if (count > 0) actorBusy[key] = count;
      else delete actorBusy[key];
      return { actorBusy };
    }),
  setError: (msg) => set({ errorMsg: msg, errorOrigin: null }),

  showError: (msg, origin) => {
    if (errorTimeoutId) window.clearTimeout(errorTimeoutId);
    errorTimeoutId = null;
    set({ errorMsg: msg, errorOrigin: origin ? { ...origin } : null });
    // An error that names a command to run stays until dismissed: eight seconds is not
    // enough to read it, switch to a terminal and come back for the command.
    if (commandInError(msg)) return;
    errorTimeoutId = window.setTimeout(() => {
      set({ errorMsg: "", errorOrigin: null });
      errorTimeoutId = null;
    }, errorReadingMs(msg));
  },

  dismissError: () => {
    if (errorTimeoutId) {
      window.clearTimeout(errorTimeoutId);
      errorTimeoutId = null;
    }
    set({ errorMsg: "", errorOrigin: null });
  },

  showNotice: (notice) => {
    if (noticeTimeoutId) {
      window.clearTimeout(noticeTimeoutId);
      noticeTimeoutId = null;
    }
    set({ notice });
    // Actionable notices remain until user dismisses/clicks action.
    const persistent = Boolean(notice.onAction && notice.actionLabel) && !notice.durationMs;
    if (!persistent) {
      noticeTimeoutId = window.setTimeout(() => {
        set({ notice: null });
        noticeTimeoutId = null;
      }, notice.durationMs || 3500);
    }
  },
  dismissNotice: (expected) => {
    if (expected && get().notice !== expected) return;
    if (noticeTimeoutId) {
      window.clearTimeout(noticeTimeoutId);
      noticeTimeoutId = null;
    }
    set({ notice: null });
  },

  setTransitioning: (v) => set({ isTransitioning: v }),
  setSidebarOpen: (v) => set({ sidebarOpen: v }),
  setPendingInboxOpen: (v) => set({ pendingInboxOpen: v }),
  setSidebarCollapsed: (v) => {
    saveSidebarCollapsed(v);
    set({ sidebarCollapsed: v });
  },
  setSidebarWidth: (v) => {
    const next = clampSidebarWidth(v);
    saveSidebarWidth(next);
    set({ sidebarWidth: next });
  },
  setShowPendingPrompts: (show) => {
    savePendingPrompts(show);
    set({ showPendingPrompts: show });
  },
  toggleSidebarCollapsed: () =>
    set((state) => {
      const next = !state.sidebarCollapsed;
      saveSidebarCollapsed(next);
      return { sidebarCollapsed: next };
    }),
  setShowScrollButton: (groupId, v) =>
    set((state) => updateChatSessionState(state, groupId, { showScrollButton: v })),
  setChatUnreadCount: (groupId, v) =>
    set((state) =>
      updateChatSessionState(state, groupId, { chatUnreadCount: Math.max(0, Number(v || 0)) }),
    ),
  incrementChatUnread: (groupId) =>
    set((state) => {
      const current = getChatSession(groupId, state.chatSessions);
      return {
        chatSessions: updateChatSession(state.chatSessions, groupId, {
          chatUnreadCount: current.chatUnreadCount + 1,
        }),
      };
    }),
  setSmallScreen: (v) => set({ isSmallScreen: v }),
  setComposerHeight: (v) => {
    const next = v === null ? null : clampComposerHeight(v);
    saveComposerHeight(next);
    set({ composerHeight: next });
  },
  setChatSidePanelLayout: (groupId, layout) =>
    set((state) => {
      const previous = getChatSession(groupId, state.chatSessions);
      const chatSessions = updateChatSession(state.chatSessions, groupId, {
        sidePanelWidth:
          layout.width === undefined ? previous.sidePanelWidth : clampSidePanelWidth(layout.width),
        presentationCompact: layout.compact ?? previous.presentationCompact,
      });
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  // Filters keep the snapshot: the next view restores the message being read from it.
  setChatFilter: (groupId, v) =>
    set((state) => {
      const chatSessions = updateChatSession(state.chatSessions, groupId, { chatFilter: v });
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  setChatSenderFilter: (groupId, v) =>
    set((state) => {
      const chatSessions = updateChatSession(state.chatSessions, groupId, {
        chatSenderFilter: normalizeChatSenderFilter(v),
      });
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  setChatScrollSnapshot: (groupId, snap) =>
    set((state) => {
      const chatSessions = updateChatSession(state.chatSessions, groupId, { scrollSnapshot: snap });
      if (chatSessions === state.chatSessions) return state;
      return { chatSessions };
    }),
  setGroupWorkView: (groupId, workView) =>
    set((state) => {
      // Going to the messages cancels a reveal of this Group's terminals not yet placed.
      const cancel =
        workView === "messages" && state.terminalReveal?.groupId === String(groupId || "").trim()
          ? { terminalReveal: null }
          : {};
      const chatSessions = updateChatSession(state.chatSessions, groupId, { workView });
      if (chatSessions === state.chatSessions) return "terminalReveal" in cancel ? cancel : state;
      saveChatSessions(chatSessions);
      return { chatSessions, ...cancel };
    }),
  setGroupTerminalPage: (groupId, page) =>
    set((state) => {
      const chatSessions = updateChatSession(state.chatSessions, groupId, {
        terminalPage: sanitizeTerminalPage(page),
      });
      if (chatSessions === state.chatSessions) return state;
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  setChatMobileSurface: (groupId, v) =>
    set((state) => {
      const chatSessions = updateChatSession(state.chatSessions, groupId, { mobileSurface: v });
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  setChatPresentationDockOpen: (groupId, v) =>
    set((state) => {
      const chatSessions = updateChatSession(state.chatSessions, groupId, {
        presentationDockOpen: v,
      });
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  setChatFilesPanelOpen: (groupId, v) =>
    set((state) => {
      const chatSessions = updateChatSession(state.chatSessions, groupId, { filesPanelOpen: v });
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  setChatVoicePreferences: (groupId, patch) =>
    set((state) => {
      const preferences: Partial<ChatSessionState> = {};
      if (patch.voiceCaptureMode !== undefined)
        preferences.voiceCaptureMode = voiceCaptureMode(patch.voiceCaptureMode);
      if (patch.voicePromptAutoRefine !== undefined)
        preferences.voicePromptAutoRefine = patch.voicePromptAutoRefine === true;
      if (patch.voiceRecognitionLanguage !== undefined)
        preferences.voiceRecognitionLanguage = voiceRecognitionLanguage(
          patch.voiceRecognitionLanguage,
        );
      const chatSessions = updateChatSession(state.chatSessions, groupId, preferences);
      if (chatSessions === state.chatSessions) return state;
      saveChatSessions(chatSessions);
      return { chatSessions };
    }),
  setWorkspaceFileViewerGroupId: (groupId) => set({ workspaceFileViewerGroupId: groupId }),
  registerChatObscuringView: () => {
    set((state) => ({ chatObscuringViews: state.chatObscuringViews + 1 }));
    let registered = true;
    return () => {
      if (!registered) return;
      registered = false;
      set((state) => ({ chatObscuringViews: state.chatObscuringViews - 1 }));
    };
  },
  setWebReadOnly: (v) => set({ webReadOnly: v }),
  setCanAccessGlobalSettings: (v) => set({ canAccessGlobalSettings: v }),
  setIsWebAdmin: (v) => set({ isWebAdmin: v }),
  // What one credential may do says nothing about the next one.
  setWebIdentityKey: (v) =>
    set((state) =>
      state.webIdentityKey === v
        ? state
        : { webIdentityKey: v, canAccessGlobalSettings: null, isWebAdmin: null },
    ),
  setSSEStatus: (v) => set({ sseStatus: v }),
  setSSEError: (v) => set({ sseError: v }),
}));
