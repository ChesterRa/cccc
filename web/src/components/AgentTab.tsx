import { NativeSessionPanel } from "../features/localSessions/NativeSessionPanel";
import { RuntimeSwitchPendingNotice } from "../features/runtimeSwitch/RuntimeSwitchPendingNotice";
import { ActorRuntimeConfirmationNotice } from "./agentTerminal/ActorRuntimeConfirmationNotice";
import { SettingsNotice } from "./modals/settings/SettingsKit";
import { useStartupInputWaiting } from "../hooks/useStartupInputWaiting";
import { isWebModelRuntime } from "../types";
import {
  compactIdentityClass,
  compactTitleBarClass,
  useTerminalTitlePaging,
} from "./agentTerminal/useTerminalTitlePaging";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type CSSProperties,
} from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import {
  Actor,
  AgentState,
  HeadlessPreviewSession,
  HeadlessStreamEvent,
  LedgerEvent,
  StreamingActivity,
  RUNTIME_INFO,
} from "../types";
import { useActorDisplayState } from "../hooks/useActorDisplayState";
import { manualStartHintShown } from "../utils/manualStartHint";
import { classNames } from "../utils/classNames";
import { formatFullTime, formatTime } from "../utils/time";
import {
  useGroupStore,
  useObservabilityStore,
  useTerminalSignalsStore,
  useUIStore,
} from "../stores";
import { ActorAcpControls } from "./headless/ActorAcpControls";
import { HeadlessRuntimePanel } from "./headless/HeadlessRuntimePanel";
import { WebModelRuntimePanel } from "./webModel/WebModelRuntimePanel";
import { DotsActorPanel } from "./webModel/DotsActorPanel";
import { GrokActorPanel } from "./webModel/GrokActorPanel";
import type { DotsActorState, GrokActorState } from "../services/api";
import { useModalStore } from "../stores";
import {
  AlertIcon,
  StopIcon,
  RefreshIcon,
  InboxIcon,
  TrashIcon,
  PlayIcon,
  EditIcon,
  TerminalIcon,
  PlusIcon,
} from "./Icons";
import { ActorPaneSizeButton, ActorQuickControls } from "./agentTerminal/ActorQuickControls";
import { SessionReplacedMark } from "./agentTerminal/SessionReplacedMark";
import { ScrollFade } from "./ScrollFade";
import { Button } from "./ui/button";
import { getRuntimeIndicatorState } from "../utils/statusIndicators";
import { UNOBSERVABLE_WORKING_STATE } from "../utils/terminalWorkingState";
import { webModelDeliveryAttention } from "../utils/webModelDeliveryStatus";
import {
  getTerminalProgramReport,
  terminalProgramStatusLabelKey,
} from "../utils/terminalProgramStatus";
import { NATIVE_SESSION_AVAILABLE, nativeSessionStatusKey } from "../utils/nativeSessionStatus";
import { runtimeConfirmationKeys } from "../utils/runtimeConfirmationKeys";
import { resumeRefusalReason, resumeRefusalText } from "../utils/resumeRefusal";
import {
  getEffectiveActorRunner,
  hasManagedRuntimeControls,
} from "../utils/headlessRuntimeSupport";
import { copyTextToClipboard } from "../utils/copy";
import { getStoppedTerminalOutputText } from "../utils/stoppedTerminalOutput";
import { fetchTerminalTail } from "../services/api/diagnostics";
import { useAgentTerminalConnection } from "./agentTerminal/useAgentTerminalConnection";
import { attachTerminalTouchScroll } from "./agentTerminal/terminalTouchScroll";
import { getTerminalTheme } from "./agentTerminal/terminalTheme";
import { fitTerminalViewport, type TerminalSize } from "./agentTerminal/terminalViewportSize";
import {
  actorHasRuntimeResumeFailure,
  actorSessionReplacement,
  actorSupportsNewSession,
  shouldFetchStoppedTerminalTail,
  shouldReconcileStoppedActorStatus,
} from "./AgentTab.model";
import { ActorAvatar } from "./ActorAvatar";

const EMPTY_STREAMING_ACTIVITIES: StreamingActivity[] = [];
const EMPTY_HEADLESS_PREVIEW_SESSIONS: HeadlessPreviewSession[] = [];
const EMPTY_HEADLESS_RAW_EVENTS: HeadlessStreamEvent[] = [];
const EMPTY_STREAMING_EVENTS: LedgerEvent[] = [];
const STOPPED_TAIL_FETCH_DELAY_MS = 350;
const STOPPED_ACTOR_STATUS_REFRESH_MS = 3000;

const copyToClipboard = copyTextToClipboard;

function normalizeActorGroupRole(role: unknown): "foreman" | "peer" {
  return String(role || "")
    .trim()
    .toLowerCase() === "foreman"
    ? "foreman"
    : "peer";
}

const ACTOR_GROUP_ROLE_BADGE_CLASS = "shrink-0 whitespace-nowrap text-xs font-normal";

interface AgentTabProps {
  actor: Actor;
  groupId: string;
  termEpoch?: number;
  agentState: AgentState | null;
  isVisible: boolean;
  density?: "compact" | "full";
  onMaximize?: () => void;
  onRestoreLayout?: () => void;
  restoreLayout?: 2 | 4;
  navigation?: ReactNode;
  onPage?: (direction: -1 | 1) => void;
  readOnly?: boolean;
  actorStatusProvisional: boolean;
  onQuit: () => void;
  onLaunch: () => void;
  onRelaunch: () => void;
  onNewSession: () => void;
  onEdit: () => void;
  onRemove: () => void;
  onInbox: () => void;
  busy: string;
  isDark: boolean;
  isSmallScreen: boolean;
  /** Called when the component detects actor status may have changed (e.g., process exited) */
  onStatusChange?: () => void;
}

export function AgentTab({
  actor,
  groupId,
  termEpoch = 0,
  agentState,
  isVisible,
  density = "full",
  onMaximize,
  onRestoreLayout,
  restoreLayout,
  navigation,
  onPage,
  readOnly,
  actorStatusProvisional,
  onQuit,
  onLaunch,
  onRelaunch,
  onNewSession,
  onEdit,
  onRemove,
  onInbox,
  busy,
  isDark,
  isSmallScreen,
  onStatusChange,
}: AgentTabProps) {
  const { t, i18n } = useTranslation("actors");
  const compact = density === "compact";
  // Derived state (must be defined before refs that use them)
  const { isRunning, workingState } = useActorDisplayState({
    groupId,
    actor,
    actorStatusProvisional,
  });
  const startupWaiting = useStartupInputWaiting(groupId, actor);
  const effectiveRunner = getEffectiveActorRunner(actor);
  const isHeadless = effectiveRunner === "headless";
  const isWebModel = isWebModelRuntime(actor.runtime);
  const isDots = actor.runtime === "chatgpt_dots";
  const isGrok = actor.runtime === "grok_web_model";
  const isEventActor = isDots || isGrok;
  const isNativeSession = Boolean(actor.external_session_id);
  const accessOnly = isWebModel || isNativeSession;
  const lifecycleActive = accessOnly ? Boolean(actor.enabled) : isRunning;
  const stoppedTerminal = !isNativeSession && !isHeadless && !isRunning;
  const groupState = useGroupStore((state) =>
    state.groupDoc?.group_id === groupId ? state.groupDoc.state : undefined,
  );
  const openActorEditor = useModalStore((state) => state.openActorEditor);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const settingsOpen = useModalStore((state) => state.modals.settings);
  const canAccessGlobalSettings = useUIStore((state) => state.canAccessGlobalSettings !== false);
  const canInspectBrowserDelivery = useUIStore(
    (state) => state.isWebAdmin === true && !state.webReadOnly,
  );
  const [eventSnapshot, setEventSnapshot] = useState<{
    groupId: string;
    actorId: string;
    runtime: Actor["runtime"];
    state: DotsActorState | GrokActorState | null;
  } | null>(null);
  const currentActorRef = useRef({ groupId, actorId: actor.id, runtime: actor.runtime });
  currentActorRef.current = { groupId, actorId: actor.id, runtime: actor.runtime };
  const receiveEventState = useCallback(
    (state: DotsActorState | GrokActorState | null) => {
      if (
        currentActorRef.current.groupId !== groupId ||
        currentActorRef.current.actorId !== actor.id ||
        currentActorRef.current.runtime !== actor.runtime
      )
        return;
      if (state && (state.group_id !== groupId || state.actor_id !== actor.id)) return;
      setEventSnapshot({ groupId, actorId: actor.id, runtime: actor.runtime, state });
    },
    [groupId, actor.id, actor.runtime],
  );
  const eventVisit =
    eventSnapshot?.groupId === groupId &&
    eventSnapshot.actorId === actor.id &&
    eventSnapshot.runtime === actor.runtime;
  // GrokActorPanel does not read Bot state in a read-only exhibit.
  const canReadEventState = canAccessGlobalSettings && !(isGrok && readOnly);
  const eventState = eventVisit && canReadEventState ? eventSnapshot.state : null;
  const eventStartKey = isNativeSession || eventState?.connected ? "dotsResume" : "dotsEnable";
  // A retired runtime no longer starts; the owner may still run until the user stops it.
  const retired = actor.runtime_retired === true;
  const canStartNewSession =
    !accessOnly && !retired && actorSupportsNewSession(actor.runtime, actor.runtime_mode);
  const hasRuntimeResumeFailure = actorHasRuntimeResumeFailure(actor);
  const sessionReplacement = actorSessionReplacement(actor);
  const sessionReplacedMark = sessionReplacement ? (
    <SessionReplacedMark
      summary={t("runtimeSessionReplaced", { time: formatFullTime(sessionReplacement.at) })}
      reasons={
        sessionReplacement.reasons.length
          ? t("runtimeSessionReplacedReasons", {
              reasons: sessionReplacement.reasons
                .map((reason) => t(`runtimeSessionReplacedReason.${reason}`))
                .join(t("runtimeSessionReplacedReasonSeparator")),
            })
          : ""
      }
    />
  ) : null;
  const runtimeResumeError = String(actor.runtime_session_last_resume_error || "").trim();
  const canControl = !readOnly;
  const actorBusy = useUIStore(
    (state) => (state.actorBusy[JSON.stringify([groupId, actor.id])] || 0) > 0,
  );
  const isBusy = actorBusy || busy.includes(actor.id);
  const latestHeadlessText = useGroupStore((state) => {
    const bucket = state.chatByGroup[String(groupId || "").trim()];
    if (!bucket) return "";
    const actorId = String(actor.id || "").trim();
    if (!actorId) return "";
    return String(bucket.latestActorTextByActorId?.[actorId] || "");
  });
  const headlessPreviewSessions = useGroupStore((state) => {
    const bucket = state.chatByGroup[String(groupId || "").trim()];
    if (!bucket) return EMPTY_HEADLESS_PREVIEW_SESSIONS;
    const actorId = String(actor.id || "").trim();
    if (!actorId) return EMPTY_HEADLESS_PREVIEW_SESSIONS;
    const sessions = bucket.previewSessionsByActorId?.[actorId];
    return Array.isArray(sessions) ? sessions : EMPTY_HEADLESS_PREVIEW_SESSIONS;
  });
  const latestHeadlessActivities = useGroupStore((state) => {
    const bucket = state.chatByGroup[String(groupId || "").trim()];
    if (!bucket) return EMPTY_STREAMING_ACTIVITIES;
    const actorId = String(actor.id || "").trim();
    if (!actorId) return EMPTY_STREAMING_ACTIVITIES;
    const activities = bucket.latestActorActivitiesByActorId?.[actorId];
    return Array.isArray(activities) ? activities : EMPTY_STREAMING_ACTIVITIES;
  });
  const rawHeadlessEvents = useGroupStore((state) => {
    const bucket = state.chatByGroup[String(groupId || "").trim()];
    if (!bucket) return EMPTY_HEADLESS_RAW_EVENTS;
    const actorId = String(actor.id || "").trim();
    if (!actorId) return EMPTY_HEADLESS_RAW_EVENTS;
    const events = bucket.rawHeadlessEventsByActorId?.[actorId];
    return Array.isArray(events) ? events : EMPTY_HEADLESS_RAW_EVENTS;
  });
  const actorStreamingEvents = useGroupStore(
    useShallow((state) => {
      if (!isHeadless || isWebModel || isNativeSession) return EMPTY_STREAMING_EVENTS;
      const events =
        state.chatByGroup[String(groupId || "").trim()]?.streamingEvents || EMPTY_STREAMING_EVENTS;
      return events.filter((event) => event.by === actor.id);
    }),
  );
  const observabilityLoaded = useObservabilityStore((s) => s.loaded);
  const loadObservability = useObservabilityStore((s) => s.load);
  const terminalScrollbackLines = useObservabilityStore((s) => s.terminalScrollbackLines);
  const setTerminalSignal = useTerminalSignalsStore((s) => s.setSignal);
  const clearTerminalSignal = useTerminalSignalsStore((s) => s.clearSignal);

  const termRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<Terminal | null>(null);
  // While this window does not write, it shows the PTY at the writer's size.
  const followSizeRef = useRef<TerminalSize | null>(null);
  const fitTerminalToContainer = useCallback(
    (fitAddon: FitAddon | null, container: HTMLDivElement | null) =>
      fitTerminalViewport({
        fitAddon,
        container,
        terminal: terminalRef.current,
        followSize: followSizeRef.current,
      }),
    [],
  );
  const fitAddonRef = useRef<FitAddon | null>(null);
  const terminalOptionsSnapshotRef = useRef({
    canControl,
    scrollbackLines: terminalScrollbackLines,
  });
  const [activated, setActivated] = useState(false);
  // Bumped to trigger a fresh WebSocket connection from the reconnect button
  const [reconnectTrigger, setReconnectTrigger] = useState(0);
  const [stoppedTerminalText, setStoppedTerminalText] = useState("");
  const [stoppedTerminalLoading, setStoppedTerminalLoading] = useState(false);

  const pasteStateRef = useRef<{ inFlight: boolean; lastAt: number }>({
    inFlight: false,
    lastAt: 0,
  });

  // Ref to avoid stale closure in WebSocket callbacks
  const canControlRef = useRef(canControl);

  // Keep ref in sync with prop
  useEffect(() => {
    canControlRef.current = canControl;
  }, [canControl]);

  // Activate the terminal only after the user has visited this actor tab at least once.
  // The work area retains visited terminals and connections for bounded navigation reuse.
  useEffect(() => {
    if (!isVisible) return;
    const timer = window.setTimeout(() => setActivated(true), 0);
    return () => window.clearTimeout(timer);
  }, [isVisible]);

  useEffect(() => {
    let cancelled = false;
    let loadingTimer: number | null = null;
    const clearTextTimer = window.setTimeout(() => {
      if (!cancelled) setStoppedTerminalText("");
    }, 0);
    if (
      !shouldFetchStoppedTerminalTail({
        activated,
        isRunning,
        isHeadless,
        groupId,
        actorId: actor.id,
        isActorBusy: isBusy,
      })
    ) {
      loadingTimer = window.setTimeout(() => {
        if (!cancelled) setStoppedTerminalLoading(false);
      }, 0);
      return () => {
        cancelled = true;
        window.clearTimeout(clearTextTimer);
        if (loadingTimer) window.clearTimeout(loadingTimer);
      };
    }

    loadingTimer = window.setTimeout(() => {
      if (!cancelled) setStoppedTerminalLoading(true);
    }, 0);
    const timer = window.setTimeout(() => {
      fetchTerminalTail(groupId, actor.id, 8000, true, true)
        .then((resp) => {
          if (cancelled) return;
          setStoppedTerminalText(
            resp.ok ? getStoppedTerminalOutputText(resp.result.text || "", workingState) : "",
          );
        })
        .catch(() => {
          if (!cancelled) setStoppedTerminalText("");
        })
        .finally(() => {
          if (!cancelled) setStoppedTerminalLoading(false);
        });
    }, STOPPED_TAIL_FETCH_DELAY_MS);

    return () => {
      cancelled = true;
      window.clearTimeout(clearTextTimer);
      if (loadingTimer) window.clearTimeout(loadingTimer);
      window.clearTimeout(timer);
    };
  }, [activated, actor.id, groupId, isBusy, isHeadless, isRunning, termEpoch, workingState]);

  useEffect(() => {
    if (!activated || observabilityLoaded) return;
    void loadObservability();
  }, [activated, loadObservability, observabilityLoaded]);

  // A daemon restart can restore an enabled actor after the Web client cached
  // running=false. While that actor is visible, reconcile against the daemon
  // until the authoritative running state arrives; otherwise the terminal
  // never connects and the stale stopped state becomes self-sustaining.
  useEffect(() => {
    if (
      !onStatusChange ||
      !shouldReconcileStoppedActorStatus({
        activated,
        isVisible,
        isRunning,
        isActorEnabled: actor.enabled !== false,
        isActorBusy: isBusy,
      })
    ) {
      return;
    }

    onStatusChange();
    const timer = window.setInterval(onStatusChange, STOPPED_ACTOR_STATUS_REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [activated, actor.enabled, isBusy, isRunning, isVisible, onStatusChange]);

  const rtInfo =
    actor.runtime && RUNTIME_INFO[actor.runtime] ? RUNTIME_INFO[actor.runtime] : RUNTIME_INFO.codex;
  const unreadCount = actor.unread_count ?? 0;
  const statusClamp2Style: CSSProperties = {
    display: "-webkit-box",
    WebkitBoxOrient: "vertical",
    WebkitLineClamp: 2,
    overflow: "hidden",
  };

  const nativeStatusKey = nativeSessionStatusKey(actor, groupState);
  // Without readable event state, the actor record decides, as for other runtimes.
  const eventPhase = isEventActor && canReadEventState ? eventState?.phase || "" : undefined;
  const runtimeIndicator = getRuntimeIndicatorState({
    isRunning: isNativeSession
      ? nativeStatusKey === NATIVE_SESSION_AVAILABLE
      : eventPhase !== undefined
        ? ["ready", "pending", "delivering", "delivered", "working"].includes(eventPhase)
        : Boolean(isRunning),
    workingState: isNativeSession
      ? "waiting"
      : eventPhase !== undefined
        ? eventPhase === "working"
          ? "working"
          : eventPhase === "failed" || eventPhase === "interrupted"
            ? "stuck"
            : "waiting"
        : workingState,
  });
  const terminalReport = getTerminalProgramReport(actor);
  const runtimeStatusText = (() => {
    if (actor.runtime_confirmation_required)
      return t(runtimeConfirmationKeys(actor.runtime).pending);
    if (startupWaiting) return t("runtimeStartupInputPending");
    if (actor.runtime_confirmation_paused === true)
      return t(
        runtimeConfirmationKeys(actor.runtime, actor.runtime_confirmation_pause_reason).paused,
      );
    if (isNativeSession) return t(nativeStatusKey);
    if (isEventActor)
      return t(
        !canReadEventState
          ? // A runtime-neutral short status; the panel shows the full note.
            "settings:dotsActor.adminStatus"
          : eventState
            ? isDots
              ? `settings:dotsActor.phases.${eventState.phase}`
              : `settings:grokWebhook.phase.${eventState.phase}`
            : eventVisit
              ? "settings:dotsActor.unavailable"
              : "common:loading",
      );
    const deliveryAttention = webModelDeliveryAttention(actor, Boolean(isRunning));
    if (deliveryAttention) return t(`chat:webModelDelivery.activity.${deliveryAttention}`);
    if (isWebModel) return t(actor.enabled ? "webAccessEnabled" : "webAccessPaused");
    if (workingState === UNOBSERVABLE_WORKING_STATE) return t("statusUnknown");
    if (!isRunning) return t("stopped");
    if (terminalReport) return t(terminalProgramStatusLabelKey(terminalReport));
    if (workingState === "error") return t("common:error");
    if (workingState === "working" || workingState === "waiting" || workingState === "stuck")
      return t(workingState);
    return t("running");
  })();
  // The LCD shapes reuse the Group's run/idle/stop vocabulary. The accessible
  // label remains the Actor's more specific status (including waiting/stuck).
  const lcdStatusShape =
    runtimeIndicator.tone === "working"
      ? "run"
      : runtimeIndicator.tone === "stop"
        ? "stop"
        : runtimeIndicator.tone === "error"
          ? undefined
          : "idle";
  const lcdStatusText =
    runtimeIndicator.tone !== "error"
      ? ""
      : workingState === UNOBSERVABLE_WORKING_STATE
        ? "?"
        : "×";
  // Why the status is what it is; the daemon's diagnostic names the next step when it
  // could not observe the agent.
  const reportedStartupWait =
    startupWaiting && terminalReport?.state === "blocked"
      ? t(terminalProgramStatusLabelKey(terminalReport))
      : undefined;
  const runtimeStatusDetail = [
    !isEventActor && !terminalReport && actor.effective_working_reason,
    reportedStartupWait,
    !isEventActor && actor.runtime_observation_error,
  ]
    .filter(Boolean)
    .join("\n");
  const handleNewSession = () => {
    if (!window.confirm(t("newSessionConfirm"))) return;
    onNewSession();
  };
  const stoppedTerminalOutputText = getStoppedTerminalOutputText(stoppedTerminalText, workingState);
  const resumeFailureNotice = hasRuntimeResumeFailure ? (
    <div
      className={classNames(
        "flex w-full max-w-xl flex-col items-center rounded-lg border px-4 py-4 text-center",
        "border-amber-500/30 bg-amber-500/10 text-amber-700",
        "dark:border-amber-300/25 dark:bg-amber-300/10 dark:text-amber-100",
      )}
      data-status-tone="warning"
    >
      <AlertIcon size={40} />
      <div className="mt-3 text-lg font-semibold text-[var(--color-text-primary)]">
        {t("runtimeResumeFailedTitle")}
      </div>
      <div className="mt-2 max-w-md text-sm leading-relaxed text-[var(--color-text-secondary)]">
        {t("runtimeResumeFailedDescription")}
      </div>
      {runtimeResumeError ? (
        <pre
          className={classNames(
            "mt-3 max-h-28 w-full overflow-auto whitespace-pre-wrap break-words rounded-md border px-3 py-2 text-left font-mono text-xs leading-relaxed",
            "border-amber-500/25 bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)]",
          )}
        >
          {runtimeResumeError}
        </pre>
      ) : null}
    </div>
  ) : null;
  const resumeRefusal = resumeRefusalReason(actor.runtime_session_refused_reason);
  // A start its saved conversation refused shows where a failed resume does.
  const resumeRefusalNotice = resumeRefusal ? (
    <div
      className={classNames(
        "flex w-full max-w-xl flex-col items-center rounded-lg border px-4 py-4 text-center",
        "border-amber-500/30 bg-amber-500/10 text-amber-700",
        "dark:border-amber-300/25 dark:bg-amber-300/10 dark:text-amber-100",
      )}
      data-status-tone="warning"
      data-resume-refused={resumeRefusal}
    >
      <AlertIcon size={40} />
      <div className="mt-3 text-lg font-semibold text-[var(--color-text-primary)]">
        {t("common:resumeRefused.title")}
      </div>
      <div className="mt-2 max-w-md text-sm leading-relaxed text-[var(--color-text-secondary)]">
        {resumeRefusalText(t, resumeRefusal)}
      </div>
    </div>
  ) : null;
  const sessionNotice = resumeRefusalNotice ?? resumeFailureNotice;
  useEffect(() => {
    terminalOptionsSnapshotRef.current.canControl = canControl;
    if (terminalRef.current) {
      terminalRef.current.options.disableStdin = !canControl || !isVisible;
      terminalRef.current.options.cursorBlink = canControl && isVisible;
    }
  }, [canControl, isVisible]);

  useEffect(() => {
    terminalOptionsSnapshotRef.current.scrollbackLines = terminalScrollbackLines;
    if (terminalRef.current) {
      terminalRef.current.options.scrollback = terminalScrollbackLines;
    }
  }, [terminalScrollbackLines]);

  // Initialize once; live option changes above must not recreate the WebSocket-bound xterm.
  useEffect(() => {
    if (!termRef.current || isHeadless || !isRunning || !activated) return;

    const term = new Terminal({
      cursorBlink: terminalOptionsSnapshotRef.current.canControl,
      // Avoid an extra blinking "outline" cursor when the terminal isn't focused.
      // Some runtimes render their own cursor; xterm's inactive cursor can look like a second cursor.
      cursorInactiveStyle: "none",
      fontSize: 13,
      fontFamily: '"JetBrains Mono", "Fira Code", "SF Mono", Menlo, Monaco, monospace',
      theme: getTerminalTheme(),
      disableStdin: !terminalOptionsSnapshotRef.current.canControl,
      // Bigger scrollback improves history browsing without going "infinite" and hurting perf.
      // Default is 8k lines; the user can override it in Global → Developer settings.
      scrollback: terminalOptionsSnapshotRef.current.scrollbackLines || 8000,
      allowProposedApi: true,
    });

    const fitAddon = new FitAddon();

    term.loadAddon(fitAddon);
    term.open(termRef.current);
    // Ensure focus works consistently across browsers (and prevents the inactive cursor style).
    const onMouseDown = () => term.focus();
    term.element?.addEventListener("mousedown", onMouseDown);

    const copySelection = async (): Promise<boolean> => {
      try {
        const sel = term.getSelection ? term.getSelection() : "";
        if (!sel) return false;
        return await copyToClipboard(sel);
      } catch {
        return false;
      }
    };

    // High-ROI copy UX:
    // - If text is selected, Ctrl/Cmd+C copies (instead of sending SIGINT to the runtime)
    // - Right-click copies selection (common web terminal behavior)
    term.attachCustomKeyEventHandler((ev) => {
      const key = (ev.key || "").toLowerCase();
      const isCopy = (ev.ctrlKey || ev.metaKey) && !ev.shiftKey && key === "c";
      const isCopyShift = (ev.ctrlKey || ev.metaKey) && ev.shiftKey && key === "c";
      const isPaste = (ev.ctrlKey || ev.metaKey) && !ev.altKey && key === "v";
      if (isCopy || isCopyShift) {
        if (term.hasSelection?.()) {
          void copySelection();
          return false; // prevent ^C from reaching the runtime
        }
      }
      if (isPaste && canControlRef.current) {
        // xterm.js intentionally doesn't map Ctrl+V to paste by default (to preserve terminal semantics),
        // but for CCCC agents the high-ROI expectation is "Ctrl/Cmd+V pastes text into the PTY".
        const readText = navigator.clipboard?.readText;
        if (typeof readText === "function") {
          // Prevent the browser's default paste behavior (xterm's textarea may also handle paste),
          // otherwise we can end up pasting the same payload multiple times.
          ev.preventDefault();
          ev.stopPropagation();

          const now = Date.now();
          if (pasteStateRef.current.inFlight) return false;
          if (now - pasteStateRef.current.lastAt < 250) return false;
          pasteStateRef.current.inFlight = true;
          pasteStateRef.current.lastAt = now;

          void readText
            .call(navigator.clipboard)
            .then((text: string) => {
              const t = (text || "").toString();
              if (!t) return;
              try {
                term.paste(t);
              } catch {
                // ignore
              }
            })
            .catch(() => {
              // If clipboard read is blocked, fall back to default behavior.
            })
            .finally(() => {
              pasteStateRef.current.inFlight = false;
            });
          return false;
        }
      }
      return true;
    });

    const onContextMenu = (ev: MouseEvent) => {
      if (!term.hasSelection?.()) return;
      ev.preventDefault();
      void copySelection();
    };
    term.element?.addEventListener("contextmenu", onContextMenu);

    terminalRef.current = term;
    fitAddonRef.current = fitAddon;

    // Initial fit: group/actor switches can mount the terminal before the dock
    // has its final dimensions. Retry across a few frames so xterm does not
    // keep a stale tiny geometry until the next manual resize.
    let fitFrame = 0;
    let fitAttempts = 0;
    const scheduleInitialFit = () => {
      fitFrame = requestAnimationFrame(() => {
        fitAttempts += 1;
        const fitted = fitTerminalToContainer(fitAddon, termRef.current);
        if (!fitted && fitAttempts < 8) scheduleInitialFit();
      });
    };
    scheduleInitialFit();

    return () => {
      if (fitFrame) cancelAnimationFrame(fitFrame);
      term.element?.removeEventListener("contextmenu", onContextMenu);
      term.element?.removeEventListener("mousedown", onMouseDown);
      term.dispose();
      terminalRef.current = null;
      fitAddonRef.current = null;
      // A new terminal learns the PTY size again from its own attach.
      followSizeRef.current = null;
    };
  }, [actor.id, groupId, isHeadless, isRunning, activated, fitTerminalToContainer]);

  const fitTerminalBeforeAttach = useCallback(() => {
    fitTerminalToContainer(fitAddonRef.current, termRef.current);
  }, [fitTerminalToContainer]);

  const {
    connectionStatus,
    connectionFailed,
    terminalReady,
    terminalWritable,
    canSendInput,
    requestReconnect,
    requestTakeover,
    sendInterrupt,
  } = useAgentTerminalConnection({
    takeoverOnAttach: false,
    activated,
    isVisible,
    isRunning,
    isHeadless,
    groupId,
    actorId: actor.id,
    actorRuntime: actor.runtime,
    canControl,
    termEpoch,
    reconnectTrigger,
    terminalRef,
    fitBeforeAttach: fitTerminalBeforeAttach,
    followSizeRef,
    onStatusChange,
    setTerminalSignal,
    clearTerminalSignal,
    setReconnectTrigger,
  });

  // Follow xterm's lifetime, while reading connection ownership live on each move.
  useEffect(() => {
    const term = terminalRef.current;
    if (!term) return;
    return attachTerminalTouchScroll(term, canSendInput);
  }, [actor.id, groupId, isHeadless, isRunning, activated, canSendInput]);

  // Size xterm's wrapper to the full followed PTY grid only while read-only,
  // clip stale out-of-grid helper textarea coords after shrink/refit,
  // and clear both those styles and any scroll offset when taking control.
  useEffect(() => {
    const termElement = terminalRef.current?.element;
    if (termElement) {
      termElement.style.minWidth = terminalWritable ? "" : "100%";
      termElement.style.width = terminalWritable ? "" : "fit-content";
      // Use `clip` (not `hidden`) so stale out-of-grid helper textarea coords do not inflate
      // termRef's scroll size, without making `.xterm` a scroll container that traps wheel chaining.
      termElement.style.overflow = terminalWritable ? "" : "clip";
    }
    if (terminalWritable && termRef.current) {
      termRef.current.scrollLeft = 0;
      termRef.current.scrollTop = 0;
    }
  }, [actor.id, groupId, isHeadless, isRunning, activated, terminalWritable]);

  // Fit terminal on visibility change and resize (with debounce to reduce jitter)
  useEffect(() => {
    if (!isVisible || !fitAddonRef.current) return;

    let resizeTimeout: ReturnType<typeof setTimeout> | null = null;

    const fit = () => {
      fitTerminalToContainer(fitAddonRef.current, termRef.current);
    };

    // Debounced fit to prevent jitter during rapid resize events
    const debouncedFit = () => {
      if (resizeTimeout) clearTimeout(resizeTimeout);
      resizeTimeout = setTimeout(fit, 100);
    };

    // Fit when becoming visible. Multiple frames cover group switches where the
    // inspector is visible before its flex container has settled.
    const initialTimers = [
      window.setTimeout(fit, 0),
      window.setTimeout(fit, 50),
      window.setTimeout(fit, 160),
    ];

    // Fit on window resize (debounced)
    window.addEventListener("resize", debouncedFit);

    // Observe container resize to catch layout changes (e.g. sidebar toggle, split pane)
    const container = termRef.current;
    let ro: ResizeObserver | null = null;
    if (container) {
      ro = new ResizeObserver(() => debouncedFit());
      ro.observe(container);
    }

    return () => {
      window.removeEventListener("resize", debouncedFit);
      if (ro) ro.disconnect();
      if (resizeTimeout) clearTimeout(resizeTimeout);
      for (const timer of initialTimers) window.clearTimeout(timer);
    };
  }, [activated, actor.id, fitTerminalToContainer, groupId, isHeadless, isRunning, isVisible]);

  // A jump can focus the pane before its PTY is ready. Hand focus to the PTY
  // once it connects only if that pane still has focus.
  useEffect(() => {
    if (!canControl) return;
    if (!isVisible) return;
    if (!terminalReady || !terminalWritable) return;
    if (isSmallScreen) return;
    const term = terminalRef.current;
    if (!term) return;
    const pane = termRef.current?.closest("[data-runtime-actor-id]");
    if (pane && document.activeElement === pane) {
      try {
        term.focus();
      } catch {
        // ignore
      }
    }
  }, [canControl, isVisible, isSmallScreen, terminalReady, terminalWritable]);

  const stateHeadline =
    String(agentState?.hot?.focus || agentState?.hot?.next_action || "").trim() ||
    t("noAgentStateYet");
  const stateTask = String(agentState?.hot?.active_task_id || "").trim();
  const blockerCount = Array.isArray(agentState?.hot?.blockers)
    ? agentState.hot.blockers.length
    : 0;
  const stateNext = String(agentState?.hot?.next_action || "").trim();
  const actorGroupRole = normalizeActorGroupRole(actor.role);
  const pageFromTitle = isVisible ? onPage : undefined;
  const titlePaging = useTerminalTitlePaging(pageFromTitle);
  const titleTouchAction = pageFromTitle ? { touchAction: "pan-y pinch-zoom" } : undefined;
  const actorTitle = actor.title || actor.id;

  const compactStatusText =
    actor.runtime_confirmation_required || startupWaiting || isNativeSession || isEventActor
      ? runtimeStatusText
      : !isRunning || workingState === UNOBSERVABLE_WORKING_STATE
        ? runtimeStatusText
        : !isHeadless && connectionStatus !== "connected"
          ? t(connectionStatus === "disconnected" ? "connectionLost" : "chat:workView.connecting")
          : workingState === "waiting" || workingState === "stuck" || workingState === "error"
            ? runtimeStatusText
            : !isHeadless && terminalReady && !terminalWritable
              ? t("readOnlyConnection")
              : "";

  const compactIdentityTitle = [
    actor.title || actor.id,
    [
      rtInfo.label,
      isHeadless
        ? (actor.effective_runtime_mode ?? actor.runtime_mode) === "acp"
          ? "ACP"
          : ""
        : "TUI",
    ]
      .filter(Boolean)
      .join(" · "),
  ].join("\n");

  return (
    <div className="@container/actor-view flex min-h-0 min-w-0 flex-col h-full">
      {compact ? (
        <div
          {...titlePaging}
          data-terminal-title-bar
          style={titleTouchAction}
          className={compactTitleBarClass(Boolean(navigation))}
        >
          <div className={compactIdentityClass(Boolean(navigation))}>
            <div className="relative h-7 w-7 shrink-0" title={compactIdentityTitle}>
              <span aria-hidden="true">
                <ActorAvatar
                  avatarUrl={actor.avatar_url || undefined}
                  avatarBadge={actor.avatar_badge || undefined}
                  runtime={actor.runtime}
                  title={actor.title || actor.id}
                  isDark={isDark}
                  sizeClassName="h-7 w-7"
                  textClassName="text-[0.625rem]"
                  className="lcd-tile"
                />
              </span>
            </div>
            <span
              className="lcd-group-symbol"
              data-lcd-shape={lcdStatusShape}
              role="img"
              aria-label={runtimeStatusText}
              title={[runtimeStatusText, runtimeStatusDetail].filter(Boolean).join("\n")}
            >
              {lcdStatusText}
            </span>
            <span
              id={`runtime-inspector-${groupId}-${actor.id}`}
              className="min-w-0 flex-1 truncate font-semibold"
              title={compactIdentityTitle}
            >
              {actorTitle}
            </span>
            {compactStatusText ? (
              <span
                className="max-w-[40%] shrink-0 truncate text-[var(--color-text-secondary)]"
                title={[compactStatusText, runtimeStatusDetail].filter(Boolean).join("\n")}
              >
                {compactStatusText}
              </span>
            ) : null}
            {sessionReplacedMark}
          </div>
          {navigation}
          <ActorQuickControls
            key={String(isVisible)}
            actorTitle={actorTitle}
            running={lifecycleActive}
            busy={isBusy}
            readOnly={!canControl}
            hasTerminal={!isHeadless}
            writable={terminalWritable}
            connected={terminalReady && connectionStatus === "connected"}
            connectionFailed={connectionFailed}
            canStartNewSession={canStartNewSession}
            pauseCcccAccess={accessOnly}
            retired={retired}
            dotsConnected={isNativeSession || Boolean(eventState?.connected)}
            unreadCount={unreadCount}
            onInterrupt={sendInterrupt}
            onLaunch={onLaunch}
            onReconnect={requestReconnect}
            onTakeover={requestTakeover}
            onNewSession={handleNewSession}
            onRestart={onRelaunch}
            onStop={onQuit}
            onEdit={onEdit}
            onInbox={onInbox}
            onRemove={onRemove}
            onMaximize={onMaximize}
            onRestoreLayout={onRestoreLayout}
            restoreLayout={restoreLayout}
          />
        </div>
      ) : null}
      {/* Agent Header */}
      <div
        {...titlePaging}
        style={titleTouchAction}
        data-terminal-expanded-header
        className={classNames(
          compact ? "hidden" : "border-b px-4 py-2 sm:px-5",
          isDark
            ? "border-white/8 bg-[linear-gradient(180deg,rgba(255,255,255,0.025),rgba(255,255,255,0.01))]"
            : "border-black/6 bg-[linear-gradient(180deg,rgba(255,255,255,0.96),rgba(248,250,252,0.88))]",
        )}
      >
        <div className="flex items-center justify-between gap-4">
          <div className="flex min-w-0 items-center gap-4">
            <div className="relative flex-shrink-0">
              <ActorAvatar
                avatarUrl={actor.avatar_url || undefined}
                avatarBadge={actor.avatar_badge || undefined}
                runtime={actor.runtime}
                title={actor.title || actor.id}
                isDark={isDark}
                sizeClassName={isSmallScreen ? "h-8 w-8" : "h-9 w-9"}
                textClassName="text-xs"
                className="lcd-tile"
              />
            </div>

            <div className="flex min-w-0 items-center gap-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2 min-w-0">
                  <span
                    id={compact ? undefined : `runtime-inspector-${groupId}-${actor.id}`}
                    className="min-w-0 truncate font-semibold text-[var(--color-text-primary)]"
                    title={actorTitle}
                  >
                    {actorTitle}
                  </span>
                  <span className={ACTOR_GROUP_ROLE_BADGE_CLASS} data-role-badge>
                    {actorGroupRole === "foreman"
                      ? t("groupRoleForeman", { defaultValue: "Foreman" })
                      : t("groupRolePeer", { defaultValue: "Peer" })}
                  </span>
                </div>
                {/* Only the text is cut short: the mark beside it keeps the area a finger hits. */}
                <div className="mt-0.5 flex min-w-0 items-center gap-1.5 text-xs text-[var(--color-text-tertiary)]">
                  <span
                    className="min-w-0 truncate"
                    title={
                      reportedStartupWait ||
                      (!isEventActor && actor.runtime_observation_error) ||
                      undefined
                    }
                  >
                    {rtInfo?.label || t("custom")} •{" "}
                    <span
                      className="lcd-group-symbol"
                      data-lcd-shape={lcdStatusShape}
                      aria-hidden="true"
                    >
                      {lcdStatusText}
                    </span>{" "}
                    {runtimeStatusText}
                  </span>
                  {sessionReplacedMark}
                </div>
                {/* Mobile-only: condensed single-line agent state */}
                {(!isEventActor || agentState) && (
                  <div
                    className={classNames(
                      "sm:hidden mt-1 text-xs truncate leading-tight",
                      stateHeadline !== t("noAgentStateYet")
                        ? "text-[var(--color-text-secondary)]"
                        : "text-[var(--color-text-muted)] italic",
                    )}
                    title={stateHeadline}
                  >
                    {stateHeadline}
                  </div>
                )}
              </div>

              {(!isEventActor || agentState) && (
                <div
                  className={classNames(
                    "hidden sm:grid min-w-0 flex-1 grid-cols-[minmax(0,1fr)_auto] items-start gap-2 rounded-xl border px-3 py-1.5 backdrop-blur-sm",
                    isDark
                      ? "max-w-[min(660px,54vw)] border-white/10 bg-white/[0.035]"
                      : "max-w-[min(660px,54vw)] border-black/8 bg-white/78",
                  )}
                  aria-label={t("agentState")}
                  data-terminal-agent-state
                >
                  <div className="min-w-0">
                    <div
                      className={classNames(
                        "min-w-0 text-sm font-medium leading-[1.15rem]",
                        stateHeadline !== t("noAgentStateYet")
                          ? "text-[var(--color-text-primary)]"
                          : isDark
                            ? "text-slate-500 italic"
                            : "text-gray-500 italic",
                      )}
                      data-status-tone={
                        stateHeadline === t("noAgentStateYet") ? "muted" : undefined
                      }
                      style={statusClamp2Style}
                      title={
                        agentState?.updated_at
                          ? `${stateHeadline}\n${t("agentStateUpdated", { time: formatFullTime(agentState.updated_at) })}`
                          : stateHeadline
                      }
                    >
                      <span>{stateHeadline}</span>
                    </div>
                    {stateTask || blockerCount > 0 || stateNext ? (
                      <div className="mt-0.5 flex min-w-0 items-center gap-1.5">
                        {stateTask ? (
                          <span className="shrink-0 text-xs" data-status-label>
                            {t("taskShort", { id: stateTask })}
                          </span>
                        ) : null}
                        {blockerCount > 0 ? (
                          <span
                            className="inline-flex shrink-0 items-center gap-1 text-xs"
                            data-status-label
                          >
                            <span
                              aria-hidden="true"
                              data-status-dot="failed"
                              className="h-1.5 w-1.5 flex-none rounded-full"
                            />
                            {t("blockersShort", { count: blockerCount })}
                          </span>
                        ) : null}
                        {stateNext ? (
                          <span
                            className={classNames(
                              "min-w-0 truncate text-xs leading-4",
                              "text-[var(--color-text-tertiary)]",
                            )}
                            title={stateNext}
                          >
                            {t("nextShort", { value: stateNext })}
                          </span>
                        ) : null}
                      </div>
                    ) : null}
                  </div>
                  {agentState?.updated_at ? (
                    <div className="shrink-0 text-xs leading-4" data-status-label>
                      {formatTime(agentState.updated_at, i18n?.language)}
                    </div>
                  ) : null}
                </div>
              )}
            </div>
          </div>
          {!compact && (navigation || onMaximize || onRestoreLayout) ? (
            <div className="flex shrink-0 items-center gap-2">
              {navigation}
              <ActorPaneSizeButton
                actorTitle={actorTitle}
                onMaximize={onMaximize}
                onRestoreLayout={onRestoreLayout}
                restoreLayout={restoreLayout}
              />
            </div>
          ) : null}
        </div>
      </div>

      <ActorRuntimeConfirmationNotice actor={actor} groupId={groupId} readOnly={readOnly} />
      <RuntimeSwitchPendingNotice actor={actor} groupId={groupId} />
      {manualStartHintShown(actor, isRunning) ? (
        <div
          role="status"
          data-manual-start-required
          className="shrink-0 border-b border-[var(--glass-border-subtle)] px-4 py-2"
        >
          <SettingsNotice tone="warning">{t("runtimeManualStartRequired")}</SettingsNotice>
        </div>
      ) : null}

      {/* Terminal or Status Area */}
      {/* contain: layout prevents terminal content changes from triggering parent layout recalculation */}
      <div
        className={classNames("flex-1 min-h-0 relative", "bg-[var(--color-bg-secondary)]")}
        style={{ contain: "layout", overflow: "hidden" }}
      >
        {isNativeSession ? (
          <NativeSessionPanel
            actor={actor}
            compact={compact}
            groupId={groupId}
            statusText={runtimeStatusText}
            isVisible={isVisible && !settingsOpen}
            canAccessRecovery={canAccessGlobalSettings && !readOnly}
          />
        ) : isHeadless ? (
          <div
            className={classNames(
              "flex h-full min-h-0 flex-col",
              compact
                ? "p-0"
                : isWebModel
                  ? "px-3 pb-3 pt-2 sm:px-4 sm:pb-4"
                  : "px-5 pb-5 pt-3 sm:px-7 sm:pb-6 sm:pt-3",
            )}
          >
            <div
              className={classNames(
                "mx-auto flex w-full min-h-0 flex-1 flex-col",
                compact ? "max-w-none gap-0" : isWebModel ? "max-w-none gap-3" : "max-w-6xl gap-4",
              )}
            >
              {isDots ? (
                <DotsActorPanel
                  groupId={groupId}
                  actorId={actor.id}
                  isRunning={isRunning}
                  isVisible={isVisible && !settingsOpen}
                  readOnly={readOnly}
                  compact={compact && Boolean(onMaximize)}
                  onSettings={() => openActorEditor(actor, "chatgpt")}
                  canAccessConnection={canAccessGlobalSettings}
                  onStateChange={receiveEventState}
                  onOpenSharedSettings={
                    canControl && canAccessGlobalSettings
                      ? () =>
                          openSettingsTarget({
                            scope: "global",
                            tab: "webModels",
                            webModelProvider: "chatgpt_web",
                            webModelSection: "connector",
                          })
                      : undefined
                  }
                />
              ) : isGrok ? (
                <GrokActorPanel
                  groupId={groupId}
                  actorId={actor.id}
                  isVisible={isVisible && !settingsOpen}
                  compact={compact}
                  readOnly={readOnly}
                  onStateChange={receiveEventState}
                  canAccessConnection={canAccessGlobalSettings}
                  onSettings={() => openActorEditor(actor, "chatgpt")}
                  onOpenSharedSettings={
                    canControl && canAccessGlobalSettings
                      ? () =>
                          openSettingsTarget({
                            scope: "global",
                            tab: "webModels",
                            webModelProvider: "grok_web",
                          })
                      : undefined
                  }
                />
              ) : isWebModel ? (
                <WebModelRuntimePanel
                  groupId={groupId}
                  actor={actor}
                  isRunning={isRunning}
                  isDark={isDark}
                  isVisible={isVisible}
                  readOnly={readOnly}
                  compact={compact}
                  canAccessConnection={canInspectBrowserDelivery}
                  onOpenSharedSettings={
                    canControl && canInspectBrowserDelivery
                      ? () =>
                          openSettingsTarget({
                            scope: "global",
                            tab: "webModels",
                            webModelProvider: "chatgpt_web",
                            webModelSection: "login",
                          })
                      : undefined
                  }
                />
              ) : null}
              {retired ? (
                <SettingsNotice tone="warning" role="status">
                  {t("common:daemonErrors.runtime_retired")}
                </SettingsNotice>
              ) : null}
              {hasManagedRuntimeControls(actor) && (
                <ActorAcpControls
                  groupId={groupId}
                  actorId={actor.id}
                  visible={isVisible}
                  readOnly={readOnly}
                />
              )}
              {!isWebModel ? (
                <div className="min-h-0 flex-1">
                  {sessionNotice && !isRunning ? (
                    <div
                      className={`flex h-full ${compact ? "min-h-0 overflow-y-auto" : "min-h-[420px]"} items-center justify-center`}
                    >
                      {sessionNotice}
                    </div>
                  ) : (
                    <HeadlessRuntimePanel
                      groupId={groupId}
                      streamingEvents={actorStreamingEvents}
                      actorId={actor.id}
                      previewSessions={headlessPreviewSessions}
                      fallbackText={latestHeadlessText}
                      fallbackActivities={latestHeadlessActivities}
                      rawEvents={rawHeadlessEvents}
                      emptyLabel={t("noStreamingOutputYet", {
                        defaultValue: "There is no streaming output to show yet.",
                      })}
                      isDark={isDark}
                      compact={compact}
                    />
                  )}
                </div>
              ) : null}
            </div>
          </div>
        ) : isRunning ? (
          // PTY agent - show terminal
          // contain: layout paint isolates layout/paint calculations to prevent jitter when terminal content updates
          // opacity transition hides initial backlog replay scrolling
          <>
            <div
              ref={termRef}
              className="h-full w-full transition-opacity duration-100"
              style={{
                contain: "layout paint",
                overflow: terminalWritable ? "hidden" : "auto",
                overscrollBehavior: terminalWritable ? undefined : "contain",
                // Also under the last whole row of a fitted writer, where the pane would show.
                backgroundColor: getTerminalTheme().background,
                opacity: terminalReady ? 1 : 0,
              }}
            />
            {/* Connection error overlay — shown when all reconnect attempts failed and terminal never became ready */}
            {connectionStatus === "disconnected" && !terminalReady && (
              <div
                className={classNames(
                  compact
                    ? "absolute inset-0 flex flex-col items-center overflow-y-auto p-2 text-xs"
                    : "absolute inset-0 flex flex-col items-center justify-center p-8",
                  "text-[var(--color-text-tertiary)] bg-[var(--glass-panel-bg)]",
                )}
              >
                <div className="mb-4">
                  <TerminalIcon size={48} />
                </div>
                <div className="text-lg font-medium mb-2">{t("connectionLost")}</div>
                <div className="text-sm text-center max-w-md mb-4">
                  {t("connectionLostDescription")}
                </div>
                {connectionFailed ? (
                  <div className="mb-4 max-w-md text-center text-xs text-amber-700 dark:text-amber-300">
                    {t("connectionRejectedHint")}
                  </div>
                ) : null}
                {canControl && (
                  <Button
                    type="button"
                    variant="default"
                    onClick={requestReconnect}
                    data-lcd-primary
                    data-terminal-primary-action
                  >
                    <RefreshIcon size={16} />
                    {t("reconnect")}
                  </Button>
                )}
              </div>
            )}
            {!compact &&
            canControl &&
            connectionStatus === "connected" &&
            terminalReady &&
            !terminalWritable ? (
              <div
                className="absolute right-4 top-4 z-10 rounded-lg border border-amber-500/30 bg-amber-500/12 px-3 py-2 text-xs font-medium text-amber-700 shadow-sm backdrop-blur dark:text-amber-200"
                data-terminal-notice
              >
                {t("terminalReadOnlyNotice", { defaultValue: "Terminal is connected read-only." })}
                <button type="button" className="ml-2 underline" onClick={requestTakeover}>
                  {t("takeControl")}
                </button>
              </div>
            ) : null}
          </>
        ) : (
          // Stopped agent
          <div
            className={classNames(
              compact
                ? "flex flex-col items-center h-full p-3 overflow-y-auto"
                : "flex flex-col items-center h-full p-8 overflow-y-auto",
              "text-[var(--color-text-tertiary)]",
            )}
          >
            <div className="flex flex-col items-center flex-shrink-0">
              {retired ? (
                <>
                  <div className="mb-4">
                    <TerminalIcon size={48} />
                  </div>
                  <div className="text-sm text-center max-w-md mb-4" role="status">
                    {t("common:daemonErrors.runtime_retired")}
                  </div>
                </>
              ) : sessionNotice ? (
                <div className="mb-4">{sessionNotice}</div>
              ) : (
                <>
                  <div className="mb-4">
                    <TerminalIcon size={48} />
                  </div>
                  <div className="text-lg font-medium mb-2">{t("agentNotRunning")}</div>
                  <div className="text-sm text-center max-w-md mb-4">
                    {t("agentStoppedDescription")}
                  </div>
                </>
              )}
              {canControl && !retired ? (
                <Button
                  type="button"
                  variant="default"
                  onClick={onLaunch}
                  disabled={isBusy}
                  aria-label={t("launchAgentLabel")}
                  data-lcd-primary
                  data-terminal-primary-action
                >
                  <PlayIcon size={16} />
                  <span>{isBusy ? t("launching") : t("launchAgent")}</span>
                </Button>
              ) : null}
            </div>
            {stoppedTerminalLoading || stoppedTerminalOutputText ? (
              <div className="mt-6 w-full max-w-xl flex-shrink-0 text-sm text-[var(--color-text-secondary)]">
                {stoppedTerminalLoading ? (
                  t("loadingLastTerminalOutput")
                ) : (
                  <pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words text-left font-mono text-xs leading-relaxed">
                    {stoppedTerminalOutputText}
                  </pre>
                )}
              </div>
            ) : (
              <div className="mt-3 text-xs text-[var(--color-text-tertiary)]">
                {t("noRecentTerminalOutput")}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Action Buttons - Scrollable on mobile with fade edges */}
      {canControl && !compact ? (
        <ScrollFade
          className={classNames("border-t select-none", "glass-header", "terminal-actions")}
          innerClassName="flex items-center gap-2 px-4 py-3 sm:px-5"
          fadeWidth={20}
        >
          {lifecycleActive ? (
            <>
              <Button
                type="button"
                variant="outline"
                onClick={onQuit}
                disabled={isBusy}
                data-lcd-key
                className="flex-shrink-0"
                aria-label={t(accessOnly ? "dotsPause" : "quitAgent")}
                title={accessOnly ? t("dotsPauseHint") : undefined}
              >
                <StopIcon size={16} />
                {!isSmallScreen && t(accessOnly ? "dotsPause" : "quit")}
              </Button>
              {!accessOnly ? (
                <Button
                  type="button"
                  variant="ghost"
                  onClick={sendInterrupt}
                  disabled={connectionStatus !== "connected" || !terminalWritable}
                  data-lcd-key
                  className="flex-shrink-0"
                  title={t("sendInterruptTitle")}
                  aria-label={t("sendInterruptLabel")}
                >
                  ⌃C
                </Button>
              ) : null}
              {!accessOnly && !retired ? (
                <Button
                  type="button"
                  variant="outline"
                  onClick={onRelaunch}
                  disabled={isBusy}
                  data-lcd-key
                  className="flex-shrink-0"
                  aria-label={t("relaunchAgent")}
                >
                  <RefreshIcon size={16} />
                  {!isSmallScreen && t("relaunch")}
                </Button>
              ) : null}
              {canStartNewSession ? (
                <Button
                  type="button"
                  variant="outline"
                  onClick={handleNewSession}
                  disabled={isBusy}
                  data-lcd-key
                  className="flex-shrink-0"
                  aria-label={t("newSessionAgent")}
                >
                  <PlusIcon size={16} />
                  {!isSmallScreen && t("newSession")}
                </Button>
              ) : null}
              <Button
                type="button"
                variant="ghost"
                onClick={onEdit}
                disabled={isBusy}
                data-lcd-key
                className="flex-shrink-0"
                aria-label={t("editAgentConfig")}
              >
                <EditIcon size={16} />
                {!isSmallScreen && t("common:edit")}
              </Button>
            </>
          ) : (
            <>
              {!stoppedTerminal && !retired ? (
                <Button
                  type="button"
                  variant="default"
                  onClick={onLaunch}
                  disabled={isBusy}
                  className="flex-shrink-0"
                  aria-label={t(accessOnly ? eventStartKey : "launchAgentLabel")}
                  data-lcd-primary
                >
                  <PlayIcon size={16} />
                  {isBusy ? t("common:loading") : t(accessOnly ? eventStartKey : "launch")}
                </Button>
              ) : null}
              {canStartNewSession ? (
                <Button
                  type="button"
                  variant="outline"
                  onClick={handleNewSession}
                  disabled={isBusy}
                  data-lcd-key
                  className="flex-shrink-0"
                  aria-label={t("newSessionAgent")}
                >
                  <PlusIcon size={16} />
                  {t("newSession")}
                </Button>
              ) : null}
              <Button
                type="button"
                variant="ghost"
                onClick={onEdit}
                disabled={isBusy}
                data-lcd-key
                className="flex-shrink-0"
                aria-label={t("editAgentConfig")}
              >
                <EditIcon size={16} />
                {!isSmallScreen && t("common:edit")}
              </Button>
            </>
          )}
          <button
            onClick={onInbox}
            data-lcd-key
            data-status-tone="neutral"
            className={classNames(
              "ml-auto flex items-center gap-1.5 rounded-xl px-4 py-2.5 text-sm min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 transition-colors flex-shrink-0 whitespace-nowrap border",
              unreadCount > 0
                ? isDark
                  ? "border-white/12 bg-white/[0.08] text-white hover:bg-white/[0.12]"
                  : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white"
                : isDark
                  ? "border-white/10 bg-white/[0.06] hover:bg-white/[0.1] text-white"
                  : "border-black/10 bg-white hover:bg-[rgb(245,245,245)] text-[rgb(35,36,37)]",
            )}
            aria-label={`${t("openInbox")}${unreadCount > 0 ? t("unreadMessages", { count: unreadCount }) : ""}`}
          >
            <InboxIcon size={16} />
            {!isSmallScreen && t("inbox")}
            {unreadCount > 0 && (
              <span
                className={classNames(
                  "text-xs px-1.5 py-0.5 rounded-full font-semibold tracking-tight shadow-sm",
                  isDark ? "bg-white text-[rgb(20,20,22)]" : "bg-[rgb(35,36,37)] text-white",
                )}
                aria-hidden="true"
                data-terminal-unread-count
              >
                {unreadCount > 99 ? "99+" : unreadCount}
              </span>
            )}
          </button>
          <button
            onClick={onRemove}
            disabled={isBusy}
            className={classNames(
              "flex items-center gap-1.5 rounded-xl px-4 py-2.5 text-sm disabled:opacity-50 min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 transition-colors flex-shrink-0 whitespace-nowrap",
              "destructive-key text-rose-600 hover:bg-rose-500/10 dark:text-rose-400",
            )}
            title={t("removeAgent")}
            aria-label={t("removeAgent")}
          >
            <TrashIcon size={16} />
            {!isSmallScreen && t("common:remove")}
          </button>
        </ScrollFade>
      ) : null}
    </div>
  );
}
