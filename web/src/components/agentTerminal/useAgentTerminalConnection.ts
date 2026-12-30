import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  frameAccessPaused,
  subscribeFrameAccess,
  useFrameAccessPaused,
} from "../../features/connect/frameAccess";

import { withAuthToken } from "../../services/api";
import { getTerminalSignalFromChunk } from "../../utils/terminalWorkingState";
import {
  createTerminalOutputController,
  type TerminalOutputCursorState,
} from "./terminalOutputController";
import { createTerminalOutputStreamWriter } from "./terminalOutputStreamWriter";
import { createTerminalReplayWriteGuard } from "./terminalReplayWriteGuard";
import { createTerminalResizeCoalescer } from "./terminalResizeCoalescer";
import {
  buildTerminalWebSocketUrl,
  buildTerminalConnectionKey,
  encodeTerminalInputFrame,
  encodeTerminalResizeFrame,
  filterTerminalInputForRuntime,
  isTerminalAttachNonRetryableErrorCode,
  isTerminalAttachStartupRaceErrorCode,
  shouldSuppressTerminalAttachErrorOutput,
  shouldRetryTerminalClose,
  TERMINAL_FRAME_WRITABLE,
} from "../../utils/terminalConnection";
import {
  bootstrapActorTerminalSignal,
  resolveTerminalConnectionUrl,
} from "./agentTerminalConnectionBootstrap";
import type { AgentTerminalConnectionArgs } from "./agentTerminalConnectionTypes";
import { followServerTerminalSize } from "./terminalViewportSize";

export type AgentTerminalConnectionStatus =
  | "disconnected"
  | "connecting"
  | "connected"
  | "reconnecting";

const TERMINAL_SHOW_DELAY_MS = 150;
const RECONNECT_BASE_DELAY_MS = 1000;
const RECONNECT_MAX_DELAY_MS = 30000;
const MAX_RECONNECT_ATTEMPTS = 10;
const STARTUP_RACE_RECONNECT_DELAY_MS = 750;
// A member still starting gets its first retries sooner; later ones back off like any other.
const STARTUP_RACE_QUICK_ATTEMPTS = 2;
// How often a page in front asks whether its terminal connection is alive, and how long it waits.
const TERMINAL_ALIVE_CHECK_MS = 15000;
const TERMINAL_ANSWER_TIMEOUT_MS = 5000;

export function useAgentTerminalConnection(args: AgentTerminalConnectionArgs) {
  const framePaused = useFrameAccessPaused();
  const {
    activated,
    isRunning,
    isHeadless,
    groupId,
    actorId,
    actorRuntime,
    canControl,
    isVisible = true,
    termEpoch,
    reconnectTrigger,
    terminalRef,
    fitBeforeAttach,
    onStatusChange,
    setTerminalSignal,
    clearTerminalSignal,
    setReconnectTrigger,
    buildCustomWebSocketUrl,
    inspectActorTail = true,
    takeoverOnAttach = true,
    resizeReadOnly = false,
    followSizeRef,
    transformInputRef,
    onCollaboration,
  } = args;

  // "disconnected" tells the reader that the connection was lost, so a terminal not opened yet or
  // between two connections waits at "connecting".
  const [connectionStatus, setConnectionStatus] =
    useState<AgentTerminalConnectionStatus>("connecting");
  const [connectionFailed, setConnectionFailed] = useState(false);
  const [attachError, setAttachError] = useState<{ key: string; code: string } | null>(null);
  const [terminalReady, setTerminalReady] = useState(false);
  const [terminalWritable, setTerminalWritable] = useState(false);
  const terminalWritableRef = useRef(false);
  const wsRef = useRef<WebSocket | null>(null);
  const reconnectAttemptRef = useRef(0);
  const reconnectTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const terminalReadyTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const terminalSignalBufferRef = useRef("");
  const terminalAttachStartupRaceRef = useRef(false);
  const lastTermEpochRef = useRef(termEpoch);
  const takeoverRequestedRef = useRef(false);

  const isRunningRef = useRef(isRunning);
  const runtimeRef = useRef(actorRuntime);
  const canControlRef = useRef(canControl);
  const visibleRef = useRef(isVisible);
  useLayoutEffect(() => {
    visibleRef.current = isVisible;
  }, [isVisible]);
  const onStatusChangeRef = useRef(onStatusChange);
  const onCollaborationRef = useRef(onCollaboration);
  useLayoutEffect(() => {
    onCollaborationRef.current = onCollaboration;
  }, [onCollaboration]);
  const setTerminalSignalRef = useRef(setTerminalSignal);
  const clearTerminalSignalRef = useRef(clearTerminalSignal);
  const updateTerminalWritable = useCallback((writable: boolean) => {
    terminalWritableRef.current = writable;
    setTerminalWritable(writable);
  }, []);
  const canSendInput = useCallback(
    () =>
      canControlRef.current &&
      !frameAccessPaused() &&
      visibleRef.current &&
      terminalWritableRef.current &&
      wsRef.current?.readyState === WebSocket.OPEN,
    [],
  );

  useEffect(() => {
    isRunningRef.current = isRunning;
    runtimeRef.current = actorRuntime;
    canControlRef.current = canControl;
    onStatusChangeRef.current = onStatusChange;
    setTerminalSignalRef.current = setTerminalSignal;
    clearTerminalSignalRef.current = clearTerminalSignal;
    if (isRunning) {
      terminalAttachStartupRaceRef.current = false;
    }
    if (!isRunning || isHeadless || !canControl) {
      const timer = window.setTimeout(() => updateTerminalWritable(false), 0);
      return () => window.clearTimeout(timer);
    }
  }, [
    actorRuntime,
    canControl,
    clearTerminalSignal,
    isHeadless,
    isRunning,
    onStatusChange,
    setTerminalSignal,
    updateTerminalWritable,
  ]);

  useEffect(() => {
    if (isRunning && !isHeadless) return;
    terminalSignalBufferRef.current = "";
    clearTerminalSignalRef.current(groupId, actorId);
  }, [actorId, groupId, isHeadless, isRunning]);

  const requestReconnect = useCallback(() => {
    reconnectAttemptRef.current = 0;
    setConnectionFailed(false);
    setReconnectTrigger((n) => n + 1);
  }, [setReconnectTrigger]);

  const sendInterrupt = useCallback(() => {
    if (
      frameAccessPaused() ||
      !visibleRef.current ||
      !canControlRef.current ||
      !terminalWritableRef.current
    )
      return;
    const ws = wsRef.current;
    if (!ws || ws.readyState !== WebSocket.OPEN) return;
    ws.send(encodeTerminalInputFrame("\x03"));
  }, []);

  const requestTakeover = useCallback(() => {
    if (!visibleRef.current) return;
    takeoverRequestedRef.current = true;
    requestReconnect();
  }, [requestReconnect]);

  useEffect(
    () =>
      subscribeFrameAccess(() => {
        if (!frameAccessPaused()) return;
        updateTerminalWritable(false);
        wsRef.current?.close();
      }),
    [updateTerminalWritable],
  );

  const terminalConnectionKey = buildTerminalConnectionKey({
    activated,
    isRunning,
    isHeadless,
    groupId,
    actorId,
    reconnectTrigger,
    canControl,
  });

  useEffect(() => {
    if (framePaused || !activated || !isRunning || isHeadless || !terminalRef.current) return;
    const replayWriteGuard = createTerminalReplayWriteGuard(terminalRef.current);

    if (reconnectTimeoutRef.current) {
      clearTimeout(reconnectTimeoutRef.current);
      reconnectTimeoutRef.current = null;
    }
    reconnectAttemptRef.current = 0;
    terminalAttachStartupRaceRef.current = false;

    let disposed = false;
    // The socket closed for a reason worth retrying and has not come back yet, whether a
    // retry is waiting or the retries ran out.
    let resumable = false;
    let disposable: { dispose: () => void } | null = null;
    let resizeDisposable: { dispose: () => void } | null = null;
    // Absolute raw PTY offsets. A snapshot is committed only after xterm has
    // parsed it; its encoded byte length never advances these cursors.
    const cursors: TerminalOutputCursorState = {
      deliveredCursor: null,
      receivedCursor: null,
      replayEndCursor: null,
    };
    let connectionGeneration = 0;
    let askIfAlive: (() => void) | null = null;
    let answerTimer: ReturnType<typeof setTimeout> | null = null;

    const connect = async () => {
      if (disposed || frameAccessPaused()) return;
      const existingWs = wsRef.current;
      if (
        existingWs &&
        (existingWs.readyState === WebSocket.OPEN || existingWs.readyState === WebSocket.CONNECTING)
      ) {
        return;
      }

      if (disposable) {
        disposable.dispose();
        disposable = null;
      }
      if (resizeDisposable) {
        resizeDisposable.dispose();
        resizeDisposable = null;
      }

      if (existingWs) {
        existingWs.close();
        wsRef.current = null;
      }

      setConnectionStatus("connecting");

      const openWebSocket = (isFirstAttach: boolean) => {
        if (disposed || frameAccessPaused()) return;
        const generation = ++connectionGeneration;
        const fittedTerm = terminalRef.current;
        const standardWsUrl = buildTerminalWebSocketUrl({
          protocol: window.location.protocol,
          host: window.location.host,
          groupId,
          actorId,
          since: isFirstAttach ? null : cursors.deliveredCursor,
          mode: canControlRef.current ? "control" : "viewer",
          takeover: canControlRef.current && (takeoverOnAttach || takeoverRequestedRef.current),
          outputFlowControl: "ack_v1",
          bootstrap: "snapshot_v1",
          cols:
            (canControlRef.current || resizeReadOnly) && visibleRef.current
              ? fittedTerm?.cols
              : undefined,
          rows:
            (canControlRef.current || resizeReadOnly) && visibleRef.current
              ? fittedTerm?.rows
              : undefined,
        });
        // An explicit takeover authorizes one attempt, not every future reconnect.
        takeoverRequestedRef.current = false;
        const wsUrl = resolveTerminalConnectionUrl(standardWsUrl, buildCustomWebSocketUrl);

        const ws = new WebSocket(withAuthToken(wsUrl));
        // A protocol refusal belongs to this socket until its close event, across renders.
        let attachNonRetryable = false;
        let serverOwnsTerminalResponses = false;
        // Per attachment: the PTY owner says in its handshake whether it reports size changes.
        let ptySizeUpdates = false;
        let answersState = false;
        ws.binaryType = "arraybuffer";
        wsRef.current = ws;

        ws.onopen = () => {
          if (disposed) {
            ws.close(1000, "Component unmounted during connection");
            return;
          }
          setConnectionStatus("connected");
          setConnectionFailed(false);
          setAttachError(null);
          updateTerminalWritable(false);
          resumable = false;
          terminalSignalBufferRef.current = "";
          // The first attach is rebuilt from either a negotiated snapshot or a
          // legacy raw replay. Tail-only reconnects keep the current viewport.
          if (isFirstAttach) {
            try {
              terminalRef.current?.reset();
            } catch {
              // ignore
            }
          }

          if (inspectActorTail) {
            bootstrapActorTerminalSignal({
              groupId,
              actorId,
              actorRuntime: runtimeRef.current,
              isDisposed: () => disposed,
              setBuffer: (value) => (terminalSignalBufferRef.current = value),
              setSignal: (signal) => setTerminalSignalRef.current(groupId, actorId, signal),
              clearSignal: () => clearTerminalSignalRef.current(groupId, actorId),
            });
          }
        };

        const observeTerminalText = (data: string) => {
          if (!data) return;
          const signal = getTerminalSignalFromChunk(
            terminalSignalBufferRef.current,
            data,
            runtimeRef.current,
          );
          terminalSignalBufferRef.current = signal.nextBuffer;
          if (signal.signalKind) {
            setTerminalSignalRef.current(groupId, actorId, {
              kind: signal.signalKind,
              updatedAt: Date.now(),
            });
          }
        };

        const handleDecoded = (data: string, replaying = false, onParsed?: () => void) => {
          if (disposed) return;
          const term = terminalRef.current;
          if (!term) {
            onParsed?.();
            return;
          }
          observeTerminalText(data);
          try {
            if (data) replayWriteGuard.write(data, replaying, onParsed);
            else onParsed?.();
          } catch (err) {
            console.error("terminal write failed", err);
            ws.close(1011, "Terminal renderer failed");
          }
        };

        const outputWriter = createTerminalOutputStreamWriter({
          write: (data, replaying, onParsed) => {
            replayWriteGuard.write(data, replaying, onParsed);
          },
          onText: observeTerminalText,
        });

        const scheduleTerminalReady = () => {
          if (terminalReadyTimeoutRef.current) return;
          terminalReadyTimeoutRef.current = setTimeout(() => {
            terminalReadyTimeoutRef.current = null;
            if (!disposed && generation === connectionGeneration) setTerminalReady(true);
          }, TERMINAL_SHOW_DELAY_MS);
        };

        const outputController = createTerminalOutputController({
          ws,
          cursors,
          outputWriter,
          getTerminal: () => terminalRef.current,
          isCurrentGeneration: () => generation === connectionGeneration,
          // An open socket is not an attachment: the host can still refuse it and close. Only an
          // accepted attach on the current connection restores the retry budget.
          onAttached: (result) => {
            if (disposed || generation !== connectionGeneration) return;
            reconnectAttemptRef.current = 0;
            answersState = result.terminal_state_query === true;
          },
          onDecoded: handleDecoded,
          onCollaboration: (collaboration) => onCollaborationRef.current?.(collaboration),
          setWritable: (writable) => {
            const gainedControl = writable && !terminalWritableRef.current;
            const lostControl = !writable && terminalWritableRef.current;
            updateTerminalWritable(writable);
            const term = terminalRef.current;
            // The writer sizes the PTY from its own window; a former writer keeps
            // that size until the new writer's size arrives. An owner that does
            // not report size changes would leave it there, so it fits instead.
            if (followSizeRef && !resizeReadOnly && ptySizeUpdates) {
              if (gainedControl) followSizeRef.current = null;
              else if (lostControl && term)
                followSizeRef.current = { cols: term.cols, rows: term.rows };
            }
            if (
              gainedControl &&
              visibleRef.current &&
              canControlRef.current &&
              term &&
              ws.readyState === WebSocket.OPEN
            ) {
              fitBeforeAttach?.();
              if (term.cols >= 10 && term.rows >= 2)
                ws.send(encodeTerminalResizeFrame(term.cols, term.rows));
            }
          },
          setServerResponseOwnership: (owned) => {
            serverOwnsTerminalResponses = owned;
          },
          resetReady: () => {
            if (terminalReadyTimeoutRef.current) {
              clearTimeout(terminalReadyTimeoutRef.current);
              terminalReadyTimeoutRef.current = null;
            }
            setTerminalReady(false);
          },
          scheduleReady: scheduleTerminalReady,
          fitAfterSnapshot: () => {
            if (visibleRef.current) fitBeforeAttach?.();
          },
          setPtySizeUpdates: (supported) => {
            ptySizeUpdates = supported;
            // A size followed on an earlier attachment would otherwise stay on
            // screen: a raw replay brings no snapshot to refit after.
            if (!supported && followSizeRef?.current) {
              followSizeRef.current = null;
              if (visibleRef.current) fitBeforeAttach?.();
            }
          },
          onServerSize: (size, fromSnapshot) => {
            if (!followSizeRef) return;
            const resized = followServerTerminalSize({
              terminal: terminalRef.current,
              followSizeRef,
              size,
              follows: !terminalWritableRef.current && !resizeReadOnly,
            });
            // Rows on screen were drawn for the old size; a fresh snapshot redraws them.
            if (resized && !fromSnapshot && generation === connectionGeneration) requestReconnect();
          },
        });

        ws.onmessage = (event) => {
          if (disposed) return;
          if (answerTimer) clearTimeout(answerTimer);
          answerTimer = null;

          if (event.data instanceof ArrayBuffer) {
            outputController.handleBinaryFrame(event.data);
          } else if (event.data instanceof Blob) {
            void event.data.arrayBuffer().then((buf) => {
              if (!disposed) outputController.handleBinaryFrame(buf);
            });
          } else if (typeof event.data === "string") {
            try {
              const msg = JSON.parse(event.data);
              if (msg.type === "terminal.attach" && msg.ok === true) {
                const result = msg.result && typeof msg.result === "object" ? msg.result : {};
                outputController.handleAttachResult(result);
                return;
              }
              if (msg.type === "terminal.input_ack" && msg.ok === false) {
                const message = String(msg.error?.message || "Terminal input was rejected.");
                handleDecoded(`\r\n[terminal] ${message}\r\n`);
                return;
              }
              if (msg.ok === false && msg.error) {
                const code = String(msg.error.code || "").trim();
                setAttachError({ key: terminalConnectionKey, code });
                if (!shouldSuppressTerminalAttachErrorOutput(code)) {
                  handleDecoded(`\r\n[error] ${msg.error.message || "Unknown error"}\r\n`);
                }
                if (isTerminalAttachNonRetryableErrorCode(code)) {
                  attachNonRetryable = true;
                }
                if (isTerminalAttachStartupRaceErrorCode(code)) {
                  terminalAttachStartupRaceRef.current = true;
                }
                onStatusChangeRef.current?.();
              }
            } catch {
              outputController.handleOutputPayload(new TextEncoder().encode(event.data));
            }
          }
        };

        const closed = (code: number) => {
          if (disposed) return;
          try {
            outputWriter.flush();
          } catch (err) {
            console.error("terminal output flush failed", err);
          }
          wsRef.current = null;
          const shouldRetry = shouldRetryTerminalClose({
            actorRunning: isRunningRef.current,
            isHeadless,
            attachNonRetryable,
            closeCode: code,
          });

          resumable = shouldRetry;
          if (shouldRetry) {
            // A member still starting retries sooner at first, from the same budget, so a terminal
            // that never comes up stops instead of retrying forever.
            const startupRace = terminalAttachStartupRaceRef.current;
            const attempt = reconnectAttemptRef.current;
            if (attempt >= MAX_RECONNECT_ATTEMPTS) {
              setConnectionStatus("disconnected");
              return;
            }

            const delay =
              startupRace && attempt < STARTUP_RACE_QUICK_ATTEMPTS
                ? STARTUP_RACE_RECONNECT_DELAY_MS
                : Math.min(RECONNECT_BASE_DELAY_MS * Math.pow(2, attempt), RECONNECT_MAX_DELAY_MS);
            setConnectionStatus("reconnecting");

            reconnectTimeoutRef.current = setTimeout(() => {
              if (startupRace) terminalAttachStartupRaceRef.current = false;
              reconnectAttemptRef.current++;
              void connect();
            }, delay);
          } else {
            setConnectionStatus("disconnected");
          }
        };

        ws.onclose = (event) => closed(event.code);
        // A phone that slept or a network that changed can leave a dead socket open, showing an
        // old screen as if it were live. Any frame is an answer. Without one the socket counts
        // as closed, and its own late close must not touch the next one.
        askIfAlive = () => {
          if (!answersState || ws.readyState !== WebSocket.OPEN) return;
          if (answerTimer) clearTimeout(answerTimer);
          ws.send(new Uint8Array([TERMINAL_FRAME_WRITABLE]));
          answerTimer = setTimeout(() => {
            answerTimer = null;
            if (document.visibilityState === "hidden" || wsRef.current !== ws) return;
            ws.onclose = null;
            ws.onmessage = null;
            ws.onerror = null;
            ws.close();
            closed(1006);
            resume();
          }, TERMINAL_ANSWER_TIMEOUT_MS);
        };

        ws.onerror = () => {
          setConnectionFailed(true);
          // onclose owns reconnect policy.
        };

        const term = terminalRef.current;
        if (term && canControlRef.current) {
          disposable = term.onData((data) => {
            if (
              !visibleRef.current ||
              ws.readyState !== WebSocket.OPEN ||
              !terminalWritableRef.current
            )
              return;
            const runtime = runtimeRef.current;
            const typed = transformInputRef?.current ? transformInputRef.current(data) : data;
            const input = filterTerminalInputForRuntime(typed, runtime, {
              replaying: replayWriteGuard.isReplaying(),
              serverResponses: serverOwnsTerminalResponses,
            });
            if (!input) return;
            if (input.includes("\r") || input.includes("\n") || input.includes("\x03")) {
              setTerminalSignalRef.current(groupId, actorId, {
                kind: "working_output",
                updatedAt: Date.now(),
              });
            }
            ws.send(encodeTerminalInputFrame(input));
          });
        }
        if (term && (canControlRef.current || resizeReadOnly)) {
          // Check ownership when the settled size is sent, including read-only attachments.
          const resizes = createTerminalResizeCoalescer((cols, rows) => {
            if (
              ws.readyState === WebSocket.OPEN &&
              visibleRef.current &&
              (terminalWritableRef.current || resizeReadOnly) &&
              cols >= 10 &&
              rows >= 2
            ) {
              ws.send(encodeTerminalResizeFrame(cols, rows));
            }
          });
          const subscription = term.onResize(({ cols, rows }) => resizes.push(cols, rows));
          resizeDisposable = {
            dispose: () => {
              subscription.dispose();
              resizes.dispose();
            },
          };
        }
      };

      // Measure before attaching; only a confirmed writer sends the resize that
      // prompts the runtime to repaint for the visible terminal.
      if (visibleRef.current) fitBeforeAttach?.();
      openWebSocket(cursors.deliveredCursor === null);
    };

    setConnectionFailed(false);
    void connect();

    // A phone back from its lock screen or a network that returns retries now, with a fresh
    // budget, instead of waiting out the back-off or staying down after the last retry. It
    // reconnects through connect(), so the delivered offset carries over and the screen and
    // scroll position stay. A close not worth retrying, and a socket open or opening, are left.
    const resume = () => {
      if (disposed || document.visibilityState === "hidden") return;
      askIfAlive?.();
      if (!resumable) return;
      const ws = wsRef.current;
      if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING))
        return;
      if (reconnectTimeoutRef.current) {
        clearTimeout(reconnectTimeoutRef.current);
        reconnectTimeoutRef.current = null;
      }
      reconnectAttemptRef.current = 0;
      setConnectionStatus("reconnecting");
      void connect();
    };
    window.addEventListener("online", resume);
    document.addEventListener("visibilitychange", resume);
    // A laptop can sleep and wake without the page ever being hidden.
    const aliveCheck = window.setInterval(() => {
      if (document.visibilityState !== "hidden" && !answerTimer) askIfAlive?.();
    }, TERMINAL_ALIVE_CHECK_MS);

    return () => {
      disposed = true;
      window.clearInterval(aliveCheck);
      if (answerTimer) clearTimeout(answerTimer);
      window.removeEventListener("online", resume);
      document.removeEventListener("visibilitychange", resume);
      if (reconnectTimeoutRef.current) {
        clearTimeout(reconnectTimeoutRef.current);
        reconnectTimeoutRef.current = null;
      }
      if (terminalReadyTimeoutRef.current) {
        clearTimeout(terminalReadyTimeoutRef.current);
        terminalReadyTimeoutRef.current = null;
      }
      if (disposable) disposable.dispose();
      if (resizeDisposable) resizeDisposable.dispose();
      if (wsRef.current) {
        if (wsRef.current.readyState === WebSocket.OPEN) {
          wsRef.current.close(1000, "Component cleanup");
        }
        wsRef.current = null;
      }
      setConnectionStatus("connecting");
      setTerminalReady(false);
      updateTerminalWritable(false);
    };
  }, [
    activated,
    framePaused,
    actorId,
    canControl,
    groupId,
    isHeadless,
    isRunning,
    fitBeforeAttach,
    buildCustomWebSocketUrl,
    resizeReadOnly,
    followSizeRef,
    transformInputRef,
    requestReconnect,
    inspectActorTail,
    takeoverOnAttach,
    terminalConnectionKey,
    terminalRef,
    updateTerminalWritable,
  ]);

  useEffect(() => {
    if (
      !isVisible ||
      !activated ||
      isHeadless ||
      !isRunning ||
      (!resizeReadOnly && (!canControl || !canSendInput()))
    )
      return;
    const term = terminalRef.current;
    const ws = wsRef.current;
    if (!term || ws?.readyState !== WebSocket.OPEN) return;
    const { cols, rows } = term;
    fitBeforeAttach?.();
    // A retained writer may regain control while hidden, after another window
    // resized the PTY. An unchanged fit emits no onResize event, so sync it here.
    // A changed fit already sent its dimensions through the resize listener.
    if (term.cols === cols && term.rows === rows && cols >= 10 && rows >= 2)
      ws.send(encodeTerminalResizeFrame(cols, rows));
  }, [
    activated,
    canControl,
    canSendInput,
    fitBeforeAttach,
    isHeadless,
    isRunning,
    isVisible,
    resizeReadOnly,
    terminalRef,
  ]);

  useEffect(() => {
    if (!activated || isHeadless || !isRunning || !terminalRef.current) return;
    if (lastTermEpochRef.current === termEpoch) return;
    lastTermEpochRef.current = termEpoch;
    requestReconnect();
  }, [activated, isHeadless, isRunning, requestReconnect, termEpoch, terminalRef]);

  return {
    connectionStatus,
    connectionFailed,
    attachErrorCode: attachError?.key === terminalConnectionKey ? attachError.code : "",
    terminalReady,
    terminalWritable,
    canSendInput,
    requestReconnect,
    requestTakeover,
    sendInterrupt,
  };
}
