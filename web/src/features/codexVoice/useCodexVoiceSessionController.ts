import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  cancelCodexVoiceAnalyst,
  fetchActiveCodexVoiceCall,
  resetCodexVoiceAnalyst,
  stopCodexVoiceCall,
  type CodexVoiceAnalystInfo,
  type CodexVoiceCallInfo,
  type CodexVoiceReadiness,
  type VoiceProviderInfo,
  type VoiceTarget,
  type VoiceTargetView,
} from "../../services/api";
import { CHET_TARGET, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import { CodexVoiceBrowserSession, type CodexVoicePhase } from "./codexVoiceSession";
import {
  codexVoiceCallReadinessProblem,
  codexVoiceErrorText,
  codexVoiceWarningText,
} from "./codexVoiceControllerText";
import { chetStartFailureText } from "../chet/chetStartProblemText";
import { useCodexVoicePolling } from "./useCodexVoicePolling";
import { useCodexVoicePreferencesState } from "./useCodexVoicePreferencesState";
import { voiceAudioSnapshot } from "../../stores/useVoiceAudioStore";
import { useCodexVoiceWindowLifecycle } from "./useCodexVoiceWindowLifecycle";
import type { VoiceConversationTurn } from "./codexVoiceProtocol";
import type { CodexVoiceOutputStatus } from "./codexVoiceProviderChannel";
import { appendVoiceCallLog, type VoiceCallLogEntry } from "./voiceCallLog";
import type { CodexVoiceEndReason } from "./codexVoiceTypes";

const ENGAGED_PHASES: CodexVoicePhase[] = ["preparing", "connecting", "stopping"];

const NO_RECOVERY_OWNERS: ProcessRecoveryOwner[] = [];

export function useCodexVoiceSessionController(enabled = true) {
  const { t } = useTranslation("modals");
  const audioRef = useRef<HTMLAudioElement>(null);
  const sessionRef = useRef<CodexVoiceBrowserSession | null>(null);
  const mountedRef = useRef(true);
  const refreshGenerationRef = useRef(0);
  const enabledRef = useRef(enabled);
  const refreshFlightRef = useRef<{
    promise: Promise<void>;
    trailingGeneration: number | null;
  } | null>(null);
  const hasSnapshotRef = useRef(false);
  useLayoutEffect(() => {
    enabledRef.current = enabled;
  }, [enabled]);
  const [phase, setPhase] = useState<CodexVoicePhase>("idle");
  const [call, setCall] = useState<CodexVoiceCallInfo | null>(null);
  const [analyst, setAnalyst] = useState<CodexVoiceAnalystInfo | null>(null);
  const analystGenerationRef = useRef<string | null>(null);
  useLayoutEffect(() => {
    analystGenerationRef.current = analyst?.generation || null;
  }, [analyst?.generation]);
  const [owned, setOwned] = useState(false);
  const [checking, setChecking] = useState(enabled);
  const [conversation, setConversation] = useState<VoiceConversationTurn[]>([]);
  // This page's call: what it handed to whom, who replied, and switches of its agent.
  const [callLog, setCallLog] = useState<VoiceCallLogEntry[]>([]);
  // A switch this page asked for, until the host confirms or refuses it.
  const [switching, setSwitching] = useState<{ requestId: string; target: VoiceTargetView } | null>(
    null,
  );
  // Who the next call starts with; a call shows its own confirmed agent instead.
  const idleTarget = useVoiceTargetStore((state) => state.idle);
  // Counts start attempts on this page, so notes about an earlier call can give way.
  const [launchCount, setLaunchCount] = useState(0);
  const [notificationPaused, setNotificationPaused] = useState(false);
  const [microphoneMuted, setMicrophoneMuted] = useState(false);
  const [playbackBlocked, setPlaybackBlocked] = useState(false);
  const [error, setError] = useState("");
  const [endReason, setEndReason] = useState<CodexVoiceEndReason | null>(null);
  const [analystError, setAnalystError] = useState("");
  // Owners belong to the message that named them; any other error hides the review entry.
  const [recovery, setRecovery] = useState<{ text: string; owners: ProcessRecoveryOwner[] } | null>(
    null,
  );
  const recoveryOwners = recovery && recovery.text === error ? recovery.owners : NO_RECOVERY_OWNERS;
  const [refreshError, setRefreshError] = useState("");
  const [outputStatus, setOutputStatus] = useState<CodexVoiceOutputStatus>({
    queued: 0,
    blocked: null,
  });
  const { preferences, supportedVoices, updatePreferences, acceptSupportedVoices } =
    useCodexVoicePreferencesState();
  const [baseReadiness, setReadiness] = useState<CodexVoiceReadiness | null>(null);
  const [providers, setProviders] = useState<VoiceProviderInfo[]>([]);
  const provider = call?.provider || preferences.provider || "codex";
  const readiness = useMemo<CodexVoiceReadiness | null>(() => {
    if (!baseReadiness) return null;
    const selected = providers.find((entry) => entry.id === provider);
    return {
      ...baseReadiness,
      realtime_provider: provider,
      realtime_credentials_available:
        selected?.credentials_available ??
        (provider === "codex" && baseReadiness.realtime_credentials_available),
      realtime_runtime_available: selected?.native_runtime_available ?? provider === "codex",
      realtime_unavailable_reason: selected?.unavailable_reason || null,
    };
  }, [baseReadiness, providers, provider]);
  const analystWorking =
    analyst?.phase === "working" ||
    Boolean(
      analyst?.structured &&
      ((analyst.queued_inputs || 0) > 0 ||
        analyst.manual_tasks?.some((task) => ["queued", "working"].includes(task.status))),
    );

  const updateAnalystSnapshot = useCallback(
    (next: CodexVoiceAnalystInfo, confirmedControl = false) => {
      if (!mountedRef.current) return;
      const session = sessionRef.current;
      if (session) {
        // An accepted control during a call also supersedes reads already in flight, such as the
        // global Chet's snapshot for a call with no Chet attached.
        if (confirmedControl) refreshGenerationRef.current += 1;
        session.updateAnalystSnapshot(next);
      } else if (analystGenerationRef.current === next.generation) {
        if (confirmedControl) {
          // Accepted controls supersede earlier reads. Ordinary ACP polling must
          // not retire the controller's slower call/readiness snapshots.
          refreshGenerationRef.current += 1;
          setChecking(false);
        }
        setAnalyst(next);
      }
    },
    [],
  );

  const refresh = useCallback(
    async (showChecking = true) => {
      if (!enabled) {
        if (showChecking) setChecking(false);
        return;
      }
      if (sessionRef.current) return;
      if (showChecking) setChecking(true);
      const existing = refreshFlightRef.current;
      if (existing) {
        // Focus, visibility and polling request one later snapshot without
        // invalidating a useful slow read already in flight.
        existing.trailingGeneration = refreshGenerationRef.current;
        return existing.promise;
      }
      const flight = { promise: Promise.resolve(), trailingGeneration: null as number | null };
      refreshFlightRef.current = flight;
      flight.promise = (async () => {
        do {
          flight.trailingGeneration = null;
          const generation = ++refreshGenerationRef.current;
          const current = () =>
            mountedRef.current &&
            enabledRef.current &&
            generation === refreshGenerationRef.current &&
            !sessionRef.current;
          const readFailed = () => {
            if (current()) {
              setRefreshError(
                t(hasSnapshotRef.current ? "codexVoiceStatusStale" : "codexVoiceStatusUnavailable"),
              );
            }
          };
          try {
            const response = await fetchActiveCodexVoiceCall();
            if (current()) {
              if (response.ok) {
                hasSnapshotRef.current = true;
                setRefreshError("");
                setCall(response.result.call);
                setAnalyst(response.result.analyst);
                setPhase((value) => (value === "failed" ? value : "idle"));
                setReadiness(response.result.readiness);
                acceptSupportedVoices(response.result.voices, response.result.default_voice);
                setProviders(response.result.providers || []);
                for (const entry of response.result.providers || [])
                  acceptSupportedVoices(entry.voices, entry.default_voice, entry.id);
              } else readFailed();
            }
          } catch {
            readFailed();
          }
          if (current()) setChecking(false);
          // An explicit Start/Stop/Cancel retires earlier pending refreshes.
          // Only a refresh requested after that action may continue reading.
        } while (
          mountedRef.current &&
          enabledRef.current &&
          !sessionRef.current &&
          flight.trailingGeneration === refreshGenerationRef.current
        );
      })().finally(() => {
        if (refreshFlightRef.current === flight) refreshFlightRef.current = null;
      });
      return flight.promise;
    },
    [acceptSupportedVoices, enabled, t],
  );

  useCodexVoiceWindowLifecycle({ refresh, mountedRef, refreshGenerationRef, sessionRef });
  useCodexVoicePolling({
    enabled,
    analyst,
    callGeneration: call?.generation ?? null,
    owned,
    sessionRef,
    refresh,
  });

  const launch = useCallback(
    async (target: VoiceTarget = CHET_TARGET) => {
      const audio = audioRef.current;
      if (!audio) return;
      setLaunchCount((count) => count + 1);
      // One call at a time: a start while any call runs says so instead of doing nothing.
      if (sessionRef.current || call) {
        setError(t("codexVoiceExistingCallStartBlocked"));
        return;
      }
      // A call needs only the voice connection, whoever it starts with: Chet's runtime starts
      // if the call later hands Chet a request, and a problem there fails only that request.
      const readinessProblem = codexVoiceCallReadinessProblem(t, readiness);
      if (readinessProblem) {
        setPhase("failed");
        setError(readinessProblem);
        return;
      }

      refreshGenerationRef.current += 1;
      setChecking(false);
      setError("");
      setEndReason(null);
      setRefreshError("");
      setSwitching(null);
      setNotificationPaused(false);
      setMicrophoneMuted(false);
      setPlaybackBlocked(false);
      setOutputStatus({ queued: 0, blocked: null });

      // The last call's log and transcript stay until the host gives this one a call, so a
      // refused microphone or failed start does not erase this page's only record of it.
      let confirmed = false;
      const session = new CodexVoiceBrowserSession({
        audio,
        preferences: { ...preferences, ...voiceAudioSnapshot() },
        entry: {
          target,
          onLog: (entry: VoiceCallLogEntry) => {
            if (mountedRef.current) setCallLog((log) => appendVoiceCallLog(log, entry));
          },
          onSwitchRejected: (requestId: string) => {
            if (mountedRef.current)
              setSwitching((current) => (current?.requestId === requestId ? null : current));
          },
          onSwitchSettled: (requestId: string) => {
            if (mountedRef.current)
              setSwitching((current) => (current?.requestId === requestId ? null : current));
          },
          onSwitchStarted: (requestId: string, next: VoiceTargetView) => {
            if (mountedRef.current) setSwitching({ requestId, target: next });
          },
        },
        callbacks: {
          onPhase: (next) => {
            if (mountedRef.current) setPhase(next);
          },
          onCall: (next) => {
            if (!mountedRef.current) return;
            if (next && !confirmed) {
              confirmed = true;
              setConversation([]);
              setCallLog([]);
            }
            setCall(next);
            if (!next) {
              if (sessionRef.current === session) sessionRef.current = null;
              setOwned(false);
              setSwitching(null);
            }
          },
          onAnalyst: (next) => {
            if (!mountedRef.current) return;
            setAnalyst(next);
          },
          onUserTranscript: () => undefined,
          onAssistantTranscript: () => undefined,
          onConversation: (turns) => {
            if (mountedRef.current) setConversation(turns);
          },
          onNotificationPaused: (paused) => {
            if (mountedRef.current) setNotificationPaused(paused);
          },
          onAnalystProgress: () => undefined,
          onAnalystResult: () => undefined,
          onPlaybackBlocked: (blocked) => {
            if (mountedRef.current) setPlaybackBlocked(blocked);
          },
          onOutputStatus: (status) => {
            if (mountedRef.current) setOutputStatus(status);
          },
          onAnalystError: (code) => {
            if (mountedRef.current) setAnalystError(codexVoiceErrorText(t, code));
          },
          onEnded: (reason) => {
            if (!mountedRef.current || sessionRef.current !== session) return;
            setError("");
            setRecovery(null);
            setEndReason(reason);
          },
          onError: (code, providerCode, owners = NO_RECOVERY_OWNERS) => {
            if (!mountedRef.current) return;
            const text = owners.length
              ? t("codexVoiceRecoveryRecordsPending")
              : codexVoiceErrorText(t, code, providerCode);
            setError(text);
            setRecovery(owners.length ? { text, owners } : null);
          },
        },
      });
      sessionRef.current = session;
      setOwned(true);
      try {
        await session.start();
      } catch {
        if (sessionRef.current === session) sessionRef.current = null;
        if (mountedRef.current) {
          setOwned(false);
          void refresh();
        }
      }
    },
    [call, preferences, readiness, refresh, t],
  );

  /** Starts a call with the given agent, or with the one this browser chose last. */
  const start = useCallback(
    (target?: VoiceTarget) => launch(target ?? useVoiceTargetStore.getState().idle),
    [launch],
  );
  /**
   * During this page's call with no Chet attached, reads the global Chet's snapshot for its
   * console and alerts. Only the snapshot is taken: the call, phase and agent are the call's own.
   */
  const syncUnboundAnalyst = useCallback(async () => {
    const session = sessionRef.current;
    // Only the voice entry's own call (an assistant call with a confirmed agent) shows Chet's
    // console beside it.
    if (!session || !owned || !call || call.mode !== "assistant" || !call.target) return;
    if (call.analyst_generation) return;
    const generation = refreshGenerationRef.current;
    const response = await fetchActiveCodexVoiceCall();
    // A control accepted meanwhile (an approval, a cancel) is newer than this read.
    if (
      !response.ok ||
      !mountedRef.current ||
      !enabledRef.current ||
      sessionRef.current !== session ||
      generation !== refreshGenerationRef.current
    )
      return;
    session.adoptUnboundAnalyst(response.result.analyst);
  }, [call, owned]);
  // The agent the entry shows: a call's own confirmed one, otherwise the next call's.
  const target: VoiceTargetView = call ? (call.target ?? CHET_TARGET) : idleTarget;
  // Who the voice talks to can change before any call, or during this page's settled call: a
  // call held in another tab is that tab's to steer, and a start, stop or switch settles first.
  const canChooseTarget =
    !(call !== null && !owned) &&
    phase !== "preparing" &&
    phase !== "connecting" &&
    phase !== "stopping" &&
    switching === null;
  /**
   * During this page's call, asks the host to switch the agent; the call changes when the host
   * confirms. With no call, it chooses who the next call starts with.
   */
  const switchTarget = useCallback(
    (next: VoiceTargetView) => {
      const session = sessionRef.current;
      if (session && owned) {
        const requestId = session.switchTarget(next);
        if (requestId) setSwitching({ requestId, target: next });
        else setError(codexVoiceErrorText(t, "event_stream_disconnected"));
        return;
      }
      if (!call && !ENGAGED_PHASES.includes(phase)) useVoiceTargetStore.getState().choose(next);
    },
    [call, owned, phase, t],
  );

  const disconnect = useCallback(async () => {
    refreshGenerationRef.current += 1;
    setError("");
    const session = sessionRef.current;
    sessionRef.current = null;
    if (session) {
      setOwned(false);
      await session.stop();
      return;
    }
    if (!call) return;
    setPhase("stopping");
    const response = await stopCodexVoiceCall(call.generation);
    if (!mountedRef.current) return;
    if (!response.ok) {
      setError(codexVoiceErrorText(t, response.error.code));
      setPhase("failed");
      return;
    }
    setCall(null);
    setPhase("idle");
  }, [call, t]);

  const cancelInvestigation = useCallback(async () => {
    if (!analyst || !analystWorking) return false;
    refreshGenerationRef.current += 1;
    setChecking(false);
    setAnalystError("");
    // The call's socket cancels only the Chet attached to it; a Chet the call does not carry (a
    // call that started with a member) is cancelled through its own control, as outside a call.
    if (
      call?.analyst_generation === analyst.generation &&
      sessionRef.current?.cancelInvestigation()
    )
      return true;
    const response = await cancelCodexVoiceAnalyst(analyst.generation);
    if (!mountedRef.current) return false;
    if (!response.ok) {
      setAnalystError(codexVoiceErrorText(t, response.error.code));
      return false;
    }
    if (!response.result.cancelled) {
      await refresh();
      return false;
    }
    return true;
  }, [analyst, analystWorking, call, refresh, t]);

  const toggleMicrophone = useCallback(() => {
    const next = !microphoneMuted;
    if (!sessionRef.current?.setMicrophoneMuted(next)) return;
    setMicrophoneMuted(next);
  }, [microphoneMuted]);

  const resumeAudio = useCallback(async () => {
    if (await sessionRef.current?.resumeAudio()) setPlaybackBlocked(false);
  }, []);

  const startNewAnalyst = useCallback(async () => {
    if (!analyst || call || analystWorking) return false;
    refreshGenerationRef.current += 1;
    setChecking(false);
    setAnalystError("");
    const response = await resetCodexVoiceAnalyst(analyst.generation);
    if (!mountedRef.current) return false;
    if (!response.ok) {
      // A failed reset may still have stopped the old session, so read the state again.
      const { code, details } = response.error;
      setAnalystError(
        chetStartFailureText(t, code, details) ??
          codexVoiceErrorText(
            t,
            code === "codex_voice_recovery_pending" ? "codex_voice_reset_recovery_pending" : code,
          ),
      );
      void refresh();
      return false;
    }
    setAnalyst(response.result.analyst);
    return true;
  }, [analyst, analystWorking, call, refresh, t]);

  const clearError = useCallback(() => {
    setError("");
    setPhase((current) => (current === "failed" ? "idle" : current));
  }, []);
  const clearAnalystError = useCallback(() => setAnalystError(""), []);

  return useMemo(
    () => ({
      audioRef,
      phase,
      call,
      analyst,
      owned,
      checking,
      conversation,
      notificationPaused,
      microphoneMuted,
      playbackBlocked,
      outputStatus,
      error,
      endNotice: endReason ? t(`codexVoiceEndNotice.${endReason}`) : "",
      analystError,
      recoveryOwners,
      refreshError,
      preferences,
      audioDeviceSnapshot: sessionRef.current?.audioPreferences() || null,
      supportedVoices,
      isStarting: phase === "preparing" || phase === "connecting",
      isEngaged: call !== null || owned || ENGAGED_PHASES.includes(phase),
      externalCall: call !== null && !owned,
      analystWorking,
      analystWarning: analyst?.warning ? codexVoiceWarningText(t, analyst.warning) : "",
      refresh,
      readiness,
      providers,
      start,
      target,
      idleTarget,
      switching,
      canChooseTarget,
      switchTarget,
      callLog,
      syncUnboundAnalyst,
      launchCount,
      disconnect,
      cancelInvestigation,
      toggleMicrophone,
      resumeAudio,
      startNewAnalyst,
      updatePreferences,
      updateAnalystSnapshot,
      clearError,
      clearAnalystError,
    }),
    [
      analyst,
      analystError,
      analystWorking,
      conversation,
      notificationPaused,
      call,
      checking,
      cancelInvestigation,
      clearError,
      clearAnalystError,
      disconnect,
      error,
      endReason,
      recoveryOwners,
      refreshError,
      microphoneMuted,
      owned,
      phase,
      preferences,
      playbackBlocked,
      outputStatus,
      refresh,
      readiness,
      providers,
      resumeAudio,
      start,
      target,
      idleTarget,
      switching,
      canChooseTarget,
      switchTarget,
      callLog,
      syncUnboundAnalyst,
      launchCount,
      startNewAnalyst,
      supportedVoices,
      toggleMicrophone,
      updatePreferences,
      updateAnalystSnapshot,
      t,
    ],
  );
}

export type CodexVoiceSessionController = ReturnType<typeof useCodexVoiceSessionController>;
