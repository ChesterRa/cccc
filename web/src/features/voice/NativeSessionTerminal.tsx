import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { useTranslation } from "react-i18next";
import { RefreshIcon, TerminalIcon } from "../../components/Icons";
import { useAgentTerminalConnection } from "../../components/agentTerminal/useAgentTerminalConnection";
import { attachTerminalTouchScroll } from "../../components/agentTerminal/terminalTouchScroll";
import { getTerminalTheme } from "../../components/agentTerminal/terminalTheme";
import { Button } from "../../components/ui/button";
import { useObservabilityStore } from "../../stores";
import { copyTextToClipboard } from "../../utils/copy";

/** What a custom footer may use: the live terminal and whether it accepts input. */
export type NativeTerminalControls = {
  terminalRef: RefObject<Terminal | null>;
  writable: boolean;
  connected: boolean;
};

/** Lets a surrounding action bar host the terminal's interrupt key. */
export type TerminalInterrupt = { generation: string; sendInterrupt(): void };

type Props = {
  generation: string;
  scopeId: string;
  isVisible: boolean;
  isRunning?: boolean;
  runtime?: string;
  readOnly?: boolean;
  buildWebSocketUrl: (query: string) => string;
  lifecycleHint: string;
  rejectedHint: string;
  reconnectHint: string;
  /** False: another connection keeps the keyboard until this one takes control. */
  takeoverOnAttach?: boolean;
  onStatusChange?: () => void;
  transformInputRef?: { current: ((data: string) => string) | null };
  /** A Group terminal's collaboration state, as the connection's checks report it. */
  onCollaboration?: (collaboration: Record<string, unknown>) => void;
  onInterruptChange?: (target: TerminalInterrupt | null) => void;
  /** Replaces the default footer. */
  renderFooter?: (controls: NativeTerminalControls) => ReactNode;
};

export function NativeSessionTerminal({
  generation,
  scopeId,
  isVisible,
  isRunning = true,
  runtime,
  readOnly = false,
  buildWebSocketUrl,
  lifecycleHint,
  rejectedHint,
  reconnectHint,
  takeoverOnAttach = true,
  onStatusChange,
  transformInputRef,
  onCollaboration,
  renderFooter,
  onInterruptChange,
}: Props) {
  const { t } = useTranslation("modals");
  const { t: tActors } = useTranslation("actors");
  const containerRef = useRef<HTMLDivElement | null>(null);
  const terminalRef = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const [reconnectTrigger, setReconnectTrigger] = useState(0);
  const scrollbackLines = useObservabilityStore((state) => state.terminalScrollbackLines);

  const fit = useCallback(() => {
    const container = containerRef.current;
    const addon = fitAddonRef.current;
    if (!container || !addon || container.clientWidth <= 50 || container.clientHeight <= 50) {
      return;
    }
    try {
      addon.fit();
    } catch {
      // The next ResizeObserver or visibility fit retries after layout settles.
    }
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    const terminal = new Terminal({
      cursorBlink: !readOnly,
      disableStdin: readOnly,
      cursorInactiveStyle: "none",
      fontSize: 13,
      fontFamily: '"JetBrains Mono", "Fira Code", "SF Mono", Menlo, Monaco, monospace',
      theme: getTerminalTheme(),
      scrollback: 8000,
      allowProposedApi: true,
    });
    const fitAddon = new FitAddon();
    terminal.loadAddon(fitAddon);
    terminal.open(container);
    terminalRef.current = terminal;
    fitAddonRef.current = fitAddon;

    const focus = () => terminal.focus();
    terminal.element?.addEventListener("mousedown", focus);
    const copySelection = async () => {
      const selection = terminal.getSelection?.() || "";
      return selection ? copyTextToClipboard(selection) : false;
    };
    terminal.attachCustomKeyEventHandler((event) => {
      const key = String(event.key || "").toLowerCase();
      if ((event.ctrlKey || event.metaKey) && key === "c" && terminal.hasSelection?.()) {
        void copySelection();
        return false;
      }
      if (!readOnly && (event.ctrlKey || event.metaKey) && key === "v") {
        const readText = navigator.clipboard?.readText;
        if (typeof readText === "function") {
          event.preventDefault();
          void readText
            .call(navigator.clipboard)
            .then((text) => {
              if (text) terminal.paste(text);
            })
            .catch(() => undefined);
          return false;
        }
      }
      return true;
    });
    const contextCopy = (event: MouseEvent) => {
      if (!terminal.hasSelection?.()) return;
      event.preventDefault();
      void copySelection();
    };
    terminal.element?.addEventListener("contextmenu", contextCopy);

    const frame = requestAnimationFrame(fit);
    return () => {
      cancelAnimationFrame(frame);
      terminal.element?.removeEventListener("mousedown", focus);
      terminal.element?.removeEventListener("contextmenu", contextCopy);
      terminal.dispose();
      terminalRef.current = null;
      fitAddonRef.current = null;
    };
  }, [generation, fit, readOnly]);

  useEffect(() => {
    if (terminalRef.current) terminalRef.current.options.scrollback = scrollbackLines || 8000;
  }, [scrollbackLines]);

  useEffect(() => {
    if (!isVisible) return;
    const timers = [0, 60, 180].map((delay) => window.setTimeout(fit, delay));
    const observer = new ResizeObserver(fit);
    if (containerRef.current) observer.observe(containerRef.current);
    window.addEventListener("resize", fit);
    return () => {
      timers.forEach((timer) => window.clearTimeout(timer));
      observer.disconnect();
      window.removeEventListener("resize", fit);
    };
  }, [fit, isVisible]);

  const noopSignal = useCallback(() => undefined, []);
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
    activated: isVisible,
    isRunning,
    isHeadless: false,
    groupId: scopeId,
    actorId: generation,
    actorRuntime: runtime,
    canControl: !readOnly,
    resizeReadOnly: readOnly,
    termEpoch: 0,
    reconnectTrigger,
    terminalRef,
    fitBeforeAttach: fit,
    setTerminalSignal: noopSignal,
    clearTerminalSignal: noopSignal,
    setReconnectTrigger,
    buildCustomWebSocketUrl: buildWebSocketUrl,
    inspectActorTail: false,
    takeoverOnAttach,
    onStatusChange,
    transformInputRef,
    onCollaboration,
  });

  // Only advertise a visible, attached writer. The connection also verifies ownership at click time.
  const canInterrupt =
    isVisible &&
    isRunning &&
    !readOnly &&
    connectionStatus === "connected" &&
    terminalReady &&
    terminalWritable;
  useLayoutEffect(() => {
    if (!onInterruptChange || !canInterrupt) return;
    onInterruptChange({ generation, sendInterrupt });
    return () => onInterruptChange(null);
  }, [onInterruptChange, canInterrupt, generation, sendInterrupt]);

  useEffect(() => {
    const terminal = terminalRef.current;
    if (!terminal) return;
    return attachTerminalTouchScroll(terminal, canSendInput);
  }, [generation, fit, canSendInput]);

  return (
    <div className="flex h-full min-h-0 flex-col bg-[var(--color-chat-bg)]">
      {/* The terminal's own ground, as a member's terminal has it, also under the last whole
          row and column, so no darker band frames it. */}
      <div
        className="relative min-h-0 flex-1"
        style={{ backgroundColor: getTerminalTheme().background }}
      >
        <div
          ref={containerRef}
          className="h-full w-full transition-opacity duration-100"
          style={{
            contain: "layout paint",
            overflow: "hidden",
            opacity: terminalReady || !isRunning ? 1 : 0,
          }}
        />
        {isRunning && connectionStatus === "disconnected" && !terminalReady ? (
          <div className="absolute inset-0 flex flex-col items-center justify-center bg-[var(--glass-panel-bg)] p-8 text-center text-[var(--color-text-tertiary)]">
            <TerminalIcon size={42} />
            <div className="mt-4 text-base font-medium text-[var(--color-text-primary)]">
              {t("codexVoiceTerminalDisconnected")}
            </div>
            <p className="mt-2 max-w-md text-sm leading-6">
              {connectionFailed ? rejectedHint : reconnectHint}
            </p>
            <Button type="button" variant="secondary" className="mt-4" onClick={requestReconnect}>
              <RefreshIcon size={15} />
              {t("codexVoiceTerminalReconnect")}
            </Button>
          </div>
        ) : null}
        {/* After the first screen, a drop keeps that screen in view: say why the keys stopped,
            and once retries give up, offer the way back that the overlay above gives at start.
            The terminal is dark in both themes, so its notices keep light text. */}
        {isRunning && terminalReady && connectionStatus !== "connected" ? (
          <div
            role="status"
            className="absolute right-4 top-4 z-10 flex items-center rounded-lg border border-amber-500/30 bg-amber-500/12 px-3 py-2 text-xs font-medium text-amber-200 shadow-sm backdrop-blur"
            data-terminal-connection-notice
          >
            {connectionStatus === "disconnected"
              ? tActors("connectionLost")
              : tActors("chat:workView.connecting")}
            {connectionStatus === "disconnected" ? (
              <button type="button" className="ml-2 underline" onClick={requestReconnect}>
                {tActors("reconnect")}
              </button>
            ) : null}
          </div>
        ) : null}
        {!takeoverOnAttach &&
        !readOnly &&
        connectionStatus === "connected" &&
        terminalReady &&
        !terminalWritable ? (
          <div
            className="absolute right-4 top-4 z-10 rounded-lg border border-amber-500/30 bg-amber-500/12 px-3 py-2 text-xs font-medium text-amber-200 shadow-sm backdrop-blur"
            data-terminal-notice
          >
            {tActors("terminalReadOnlyNotice")}
            <button type="button" className="ml-2 underline" onClick={requestTakeover}>
              {tActors("takeControl")}
            </button>
          </div>
        ) : null}
      </div>

      {renderFooter ? (
        renderFooter({
          terminalRef,
          writable: terminalWritable,
          connected: connectionStatus === "connected" && terminalReady,
        })
      ) : onInterruptChange ? null : (
        // The hint and Ctrl+C belong to the pane, so they take its colours, not the terminal's.
        <footer className="flex flex-none items-center justify-between gap-3 border-t border-[var(--glass-border-subtle)] px-3 py-2">
          <p
            className={`min-w-0 text-xs leading-5 text-[var(--color-text-muted)]${readOnly ? "" : " truncate"}`}
          >
            {lifecycleHint}
          </p>
          {!readOnly && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={sendInterrupt}
              disabled={connectionStatus !== "connected" || !terminalWritable}
              className="flex-none"
            >
              Ctrl+C
            </Button>
          )}
        </footer>
      )}
    </div>
  );
}
