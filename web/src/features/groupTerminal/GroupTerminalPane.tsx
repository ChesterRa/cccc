import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { ClipboardIcon, CopyIcon, CloseIcon, StopIcon, TerminalIcon } from "../../components/Icons";
import { ActorPaneSizeButton } from "../../components/agentTerminal/ActorQuickControls";
import {
  compactIdentityClass,
  compactTitleBarClass,
  useTerminalTitlePaging,
  type TerminalPageAction,
} from "../../components/agentTerminal/useTerminalTitlePaging";
import { Button } from "../../components/ui/button";
import { framedTouchKeyGap } from "../../components/ui/toolbarKey";
import { useModalA11y } from "../../hooks/useModalA11y";
import { getGroupTerminalWebSocketUrl } from "../../services/api/groupTerminal";
import { copyTextToClipboard } from "../../utils/copy";
import { memberDisplayNames } from "../../utils/memberDisplayNames";
import { isTerminalReport } from "../../utils/terminalConnection";
import { NativeSessionTerminal, type NativeTerminalControls } from "../voice/NativeSessionTerminal";
import { controlCharacter, terminalKeySequence, type TerminalKey } from "./groupTerminalKeys";
import {
  GroupTerminalCollaborationBanners,
  GroupTerminalCollaborationControls,
  headerButton,
} from "./GroupTerminalCollaboration";
import {
  inviteeName,
  mayJoinGroupTerminal,
  type GroupTerminalMember,
} from "./groupTerminalCollaborationModel";
import { terminalText } from "./groupTerminalText";
import {
  EXITED_AT_START,
  useGroupTerminal,
  useGroupTerminalStore,
  type GroupTerminalFailure,
} from "./groupTerminalStore";

type Props = {
  groupId: string;
  titleId: string;
  isVisible: boolean;
  density: "compact" | "full";
  onMaximize?: () => void;
  onRestoreLayout?: () => void;
  restoreLayout?: 2 | 4;
  onDismissPane?: () => void;
  navigation?: ReactNode;
  /** Pages the grid from a sideways swipe on the title bar, as on agent panes. */
  onPage?: TerminalPageAction;
  /** The Group's members the user can invite into the terminal. */
  members?: GroupTerminalMember[];
  /**
   * Opening the shell here moves the keyboard into it, as a member key does on a desktop. On a
   * phone the soft keyboard waits for a tap into the terminal.
   */
  keyboardFocus?: boolean;
};

const NO_MEMBERS: GroupTerminalMember[] = [];
// touch-target-sm lowers the 44px touch minimum (index.css) to 36px wide, so eight
// keys fit on a 320px phone; they keep a 44px height.
const keyButton =
  "touch-target-sm flex h-11 min-w-0 flex-1 items-center justify-center rounded-md border border-white/15 bg-white/5 px-1 text-xs font-medium text-slate-100 disabled:opacity-40 aria-pressed:bg-white/25 focus-visible:outline-2 focus-visible:outline-white/60";

type Translate = (key: string, options?: Record<string, unknown>) => string;

function failureText(t: Translate, failure: GroupTerminalFailure): string {
  if (failure.action === "status") {
    return t("groupTerminal.statusFailed", { message: failure.message });
  }
  if (failure.code === "runtime_start_busy") return t("groupTerminal.busy");
  if (failure.code === EXITED_AT_START) return t("groupTerminal.exitedAtStart");
  if (failure.code === "group_workspace_unavailable") return t("groupTerminal.noWorkspace");
  return t(failure.action === "stop" ? "groupTerminal.closeFailed" : "groupTerminal.openFailed", {
    message: failure.message,
  });
}

// Pressing a key must not move focus out of the terminal, or a phone closes its keyboard.
const keepFocus = (event: { preventDefault: () => void }) => event.preventDefault();

/**
 * Once the shell the user opened is connected, the focus that fell to the page with the Open
 * button goes into the terminal. A focus the user has put anywhere else meanwhile stays there.
 */
function FocusOnConnect({
  terminalRef,
  onDone,
}: {
  terminalRef: NativeTerminalControls["terminalRef"];
  onDone: () => void;
}) {
  useEffect(() => {
    const active = document.activeElement;
    if (!active || active === document.body) terminalRef.current?.focus();
    onDone();
  }, [terminalRef, onDone]);
  return null;
}

const KEYS: Array<{ key: TerminalKey; label: string; name?: string }> = [
  { key: "escape", label: "Esc" },
  { key: "tab", label: "Tab" },
  { key: "left", label: "←", name: "groupTerminal.keyLeft" },
  { key: "up", label: "↑", name: "groupTerminal.keyUp" },
  { key: "down", label: "↓", name: "groupTerminal.keyDown" },
  { key: "right", label: "→", name: "groupTerminal.keyRight" },
];

export function GroupTerminalPane({
  groupId,
  titleId,
  isVisible,
  density,
  onMaximize,
  onRestoreLayout,
  restoreLayout,
  onDismissPane,
  navigation,
  onPage,
  members = NO_MEMBERS,
  keyboardFocus = false,
}: Props) {
  const { t } = useTranslation("chat");
  const compact = density === "compact";
  const pageFromTitle = isVisible ? onPage : undefined;
  const titlePaging = useTerminalTitlePaging(pageFromTitle);
  const entry = useGroupTerminal(groupId);
  const refresh = useGroupTerminalStore((state) => state.refresh);
  const start = useGroupTerminalStore((state) => state.start);
  const stop = useGroupTerminalStore((state) => state.stop);
  const discardPrepared = useGroupTerminalStore((state) => state.discardPrepared);
  const applyCollaboration = useGroupTerminalStore((state) => state.applyCollaboration);
  // The generation the user asked to close: a confirmation never reaches a reopened shell.
  const [confirmClose, setConfirmClose] = useState<string | null>(null);
  // Text for the paste box, shown when the page cannot read the clipboard itself.
  const [pasteBox, setPasteBox] = useState<string | null>(null);
  // The recent output laid out as plain text, for selecting on a phone; null when closed.
  const [selectText, setSelectText] = useState<string | null>(null);
  // The footer receives the live terminal; the header's select-text button reads it here.
  const terminalRefHolder = useRef<NativeTerminalControls["terminalRef"] | null>(null);
  // Set by the user's own Open: the button that held the focus gives way to the shell, and
  // the focus would otherwise fall to the page.
  const [focusOnConnect, setFocusOnConnect] = useState(false);
  const focusDone = useCallback(() => setFocusOnConnect(false), []);
  const [ctrlHeld, setCtrlHeld] = useState(false);
  const ctrlHeldRef = useRef(false);
  const lockHeldRef = useRef(false);
  const { generation, running, pending, failure, prepared, collaboration } = entry;
  const chet = t("groupTerminal.chet");
  const invited = collaboration?.invited;
  const invitedId = invited?.kind === "member" ? invited.actor_id : null;
  const memberNames = useMemo(() => {
    const candidates = members.filter(mayJoinGroupTerminal);
    // A hidden invitee still owns the invitation. Include its ID only for naming.
    if (invitedId && !candidates.some((member) => member.id === invitedId)) {
      candidates.push({ id: invitedId });
    }
    return memberDisplayNames(candidates, [chet]);
  }, [members, invitedId, chet]);
  const name = inviteeName(collaboration, memberNames, chet);
  const lockHeld = Boolean(name && collaboration?.lock?.held);
  // Without a status, the closed view cannot say the terminal is closed. Opening stays
  // possible after any failure, as it returns the running terminal when there is one.
  const statusUnknown = !entry.loaded && failure !== null;

  // Opening the view rereads the status, so a terminal opened elsewhere is found.
  useEffect(() => {
    if (isVisible) void refresh(groupId);
  }, [groupId, isVisible, refresh]);

  // An Open that failed leaves no shell to move into; one the user left while it connected, or
  // that is now on a phone's width, must not take the focus later.
  useEffect(() => {
    if (failure || !isVisible || !keyboardFocus) setFocusOnConnect(false);
  }, [failure, isVisible, keyboardFocus]);

  // A held on-screen Ctrl applies to the next typed character only. The input hook reads
  // these refs, so they change together with the key's state, never a render later.
  const releaseCtrl = useCallback(() => {
    ctrlHeldRef.current = false;
    setCtrlHeld(false);
  }, []);
  const holdCtrl = useCallback(() => {
    ctrlHeldRef.current = true;
    setCtrlHeld(true);
  }, []);
  const transformInputRef = useRef<((data: string) => string) | null>((data) => {
    // Focus and mouse reports and replies come from the terminal, not a key press.
    if (isTerminalReport(data)) return data;
    // While the invited agent holds the lock, keys are dropped, not kept for later.
    if (lockHeldRef.current) return "";
    if (!ctrlHeldRef.current) return data;
    ctrlHeldRef.current = false;
    setCtrlHeld(false);
    return controlCharacter(data) ?? data;
  });
  useLayoutEffect(() => {
    lockHeldRef.current = lockHeld;
  }, [lockHeld]);

  useEffect(() => {
    setConfirmClose(null);
    setPasteBox(null);
    setSelectText(null);
    releaseCtrl();
  }, [generation, releaseCtrl]);

  const buildWebSocketUrl = useCallback(
    (query: string) => getGroupTerminalWebSocketUrl(groupId, generation || "", query),
    [groupId, generation],
  );
  const onStatusChange = useCallback(() => void refresh(groupId), [groupId, refresh]);
  const onCollaboration = useCallback(
    (value: Record<string, unknown>) => {
      if (generation) applyCollaboration(groupId, generation, value);
    },
    [applyCollaboration, generation, groupId],
  );

  const renderFooter = ({ terminalRef, writable, connected }: NativeTerminalControls) => {
    // The same ref object on every render, so keeping it here has no other effect.
    terminalRefHolder.current = terminalRef;
    // Input typed while the connection is down would be lost; during the invited agent's
    // lock it would be dropped.
    const canType = writable && connected && !lockHeld;
    const send = (key: TerminalKey) => {
      const terminal = terminalRef.current;
      if (!terminal || !canType) return;
      terminal.input(terminalKeySequence(key, terminal.modes.applicationCursorKeysMode), false);
    };
    const pasteText = (text: string) => {
      const terminal = terminalRef.current;
      if (!terminal || !canType || !text) return false;
      // Pasted text goes in as written: a held Ctrl is for typing.
      releaseCtrl();
      terminal.paste(text);
      return true;
    };
    // Plain http off this machine (a LAN or Tailscale address) has no clipboard API, and the
    // user may refuse the permission: then the text is pasted into a box first.
    const pasteClipboard = () => {
      const readText = navigator.clipboard?.readText;
      if (typeof readText !== "function") {
        setPasteBox("");
        return;
      }
      void readText
        .call(navigator.clipboard)
        .then(pasteText)
        .catch(() => setPasteBox(""));
    };
    const closePasteBox = () => {
      setPasteBox(null);
      terminalRef.current?.focus();
    };
    return (
      <>
        {focusOnConnect && isVisible && keyboardFocus && connected && writable ? (
          <FocusOnConnect terminalRef={terminalRef} onDone={focusDone} />
        ) : null}
        <GroupTerminalCollaborationBanners
          groupId={groupId}
          collaboration={collaboration}
          name={name}
        />
        {prepared ? (
          <PreparedCommand
            command={prepared}
            canPaste={canType}
            hint={
              canType
                ? "groupTerminal.preparedHint"
                : connected
                  ? "groupTerminal.preparedReadOnlyHint"
                  : "groupTerminal.preparedConnectingHint"
            }
            onPaste={() => {
              if (pasteText(prepared)) discardPrepared(groupId);
            }}
            onDiscard={() => discardPrepared(groupId)}
          />
        ) : null}
        {pasteBox !== null ? (
          <PasteBox
            value={pasteBox}
            canPaste={canType}
            onChange={setPasteBox}
            onPaste={() => {
              if (pasteText(pasteBox)) closePasteBox();
            }}
            onDiscard={closePasteBox}
          />
        ) : null}
        <div
          role="toolbar"
          aria-label={t("groupTerminal.keys")}
          className="hidden flex-none items-center gap-0.5 overflow-x-auto border-t border-white/10 bg-[#111214] px-1 py-1.5 pointer-coarse:flex"
          data-group-terminal-keys
        >
          {KEYS.slice(0, 2).map(({ key, label }) => (
            <button
              key={key}
              type="button"
              className={keyButton}
              disabled={!canType}
              onPointerDown={keepFocus}
              onMouseDown={keepFocus}
              onClick={() => send(key)}
            >
              {label}
            </button>
          ))}
          <button
            type="button"
            className={keyButton}
            aria-pressed={ctrlHeld}
            disabled={!canType}
            title={t("groupTerminal.ctrlHint")}
            onPointerDown={keepFocus}
            onMouseDown={keepFocus}
            onClick={() => (ctrlHeld ? releaseCtrl() : holdCtrl())}
          >
            Ctrl
          </button>
          {KEYS.slice(2).map(({ key, label, name }) => (
            <button
              key={key}
              type="button"
              className={keyButton}
              disabled={!canType}
              aria-label={name ? t(name) : undefined}
              onPointerDown={keepFocus}
              onMouseDown={keepFocus}
              onClick={() => send(key)}
            >
              {label}
            </button>
          ))}
          <button
            type="button"
            className={keyButton}
            disabled={!canType}
            aria-label={t("groupTerminal.pasteClipboard")}
            title={t("groupTerminal.pasteClipboard")}
            onPointerDown={keepFocus}
            onMouseDown={keepFocus}
            onClick={pasteClipboard}
          >
            <ClipboardIcon size={15} />
          </button>
        </div>
      </>
    );
  };

  const header = (
    <div
      {...titlePaging}
      data-terminal-title-bar
      style={pageFromTitle ? { touchAction: "pan-y pinch-zoom" } : undefined}
      className={
        compact
          ? compactTitleBarClass(Boolean(navigation))
          : "flex shrink-0 items-center gap-3 border-b border-[var(--glass-border-subtle)] px-4 py-2 sm:px-5"
      }
    >
      <div
        className={
          compact
            ? compactIdentityClass(Boolean(navigation))
            : "flex min-w-0 flex-1 items-center gap-2"
        }
      >
        <span
          aria-hidden="true"
          className={`lcd-tile flex shrink-0 items-center justify-center ${compact ? "h-7 w-7 pointer-coarse:h-8 pointer-coarse:w-8" : "h-9 w-9"}`}
        >
          <TerminalIcon size={compact ? 15 : 18} />
        </span>
        <span
          id={titleId}
          className={`min-w-0 truncate font-semibold ${compact ? "flex-1" : "text-sm"}`}
        >
          {t("groupTerminal.title")}
        </span>
        {!compact ? (
          <span className="hidden min-w-0 truncate text-xs text-[var(--color-text-secondary)] sm:inline">
            {t("groupTerminal.where")}
          </span>
        ) : null}
      </div>
      {navigation}
      <div className={`ml-auto flex min-w-0 shrink items-center gap-0.5 ${framedTouchKeyGap}`}>
        {running && generation ? (
          <GroupTerminalCollaborationControls
            groupId={groupId}
            collaboration={collaboration}
            name={name}
            members={members}
            memberNames={memberNames}
            labelled={!compact}
          />
        ) : null}
        {running && generation ? (
          // Touch screens only: elsewhere the terminal's own text selects with the mouse.
          <span className="hidden pointer-coarse:contents">
            <button
              type="button"
              className={headerButton}
              data-lcd-key
              aria-pressed={selectText !== null}
              onClick={() => {
                const terminal = terminalRefHolder.current?.current;
                if (selectText !== null) setSelectText(null);
                else if (terminal) setSelectText(terminalText(terminal));
              }}
              title={t("groupTerminal.selectText")}
              aria-label={t("groupTerminal.selectText")}
              data-group-terminal-select-text
            >
              <CopyIcon size={14} />
            </button>
          </span>
        ) : null}
        {running && generation ? (
          <button
            type="button"
            className={headerButton}
            data-lcd-key
            disabled={pending !== null}
            onClick={() => setConfirmClose(generation)}
            title={t("groupTerminal.close")}
            aria-label={t("groupTerminal.close")}
            data-group-terminal-close
          >
            <StopIcon size={13} />
          </button>
        ) : null}
        {!running && onDismissPane ? (
          <button
            type="button"
            className={headerButton}
            data-lcd-key
            disabled={pending !== null}
            onClick={onDismissPane}
            title={t("groupTerminal.hidePane")}
            aria-label={t("groupTerminal.hidePane")}
          >
            <CloseIcon size={14} />
          </button>
        ) : null}
        <ActorPaneSizeButton
          actorTitle={t("groupTerminal.title")}
          onMaximize={onMaximize}
          onRestoreLayout={onRestoreLayout}
          restoreLayout={restoreLayout}
          className={headerButton}
        />
      </div>
    </div>
  );

  return (
    <div
      className="@container/actor-view flex h-full min-h-0 min-w-0 flex-col"
      // A paste from the system menu or keyboard reaches the terminal after this.
      onPasteCapture={releaseCtrl}
      data-group-terminal-pane
    >
      {header}
      {running && generation ? (
        <div className="relative flex min-h-0 flex-1 flex-col">
          {confirmClose || failure ? (
            <div
              className="absolute inset-x-3 top-3 z-20 flex flex-wrap items-center gap-2 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-elevated)] px-3 py-2 text-xs text-[var(--color-text-primary)] shadow-sm"
              role={confirmClose ? "alertdialog" : "alert"}
              aria-label={confirmClose ? t("groupTerminal.close") : undefined}
              data-group-terminal-notice
            >
              <span className="min-w-0 flex-1">
                {confirmClose
                  ? t("groupTerminal.closeConfirm")
                  : failure && failureText(t, failure)}
              </span>
              {confirmClose ? (
                <>
                  <Button
                    type="button"
                    size="sm"
                    variant="destructive"
                    disabled={pending !== null}
                    onClick={() => {
                      setConfirmClose(null);
                      void stop(groupId, confirmClose);
                    }}
                    data-group-terminal-close-confirm
                  >
                    {t("groupTerminal.closeAction")}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={() => setConfirmClose(null)}
                  >
                    {t("common:cancel")}
                  </Button>
                </>
              ) : null}
            </div>
          ) : null}
          <NativeSessionTerminal
            key={generation}
            generation={generation}
            scopeId={`group-terminal:${groupId}`}
            isVisible={isVisible}
            buildWebSocketUrl={buildWebSocketUrl}
            lifecycleHint=""
            rejectedHint={t("groupTerminal.rejected")}
            reconnectHint={t("groupTerminal.reconnect")}
            takeoverOnAttach={false}
            onStatusChange={onStatusChange}
            transformInputRef={transformInputRef}
            onCollaboration={onCollaboration}
            renderFooter={renderFooter}
          />
          {selectText !== null ? (
            <SelectTextView text={selectText} onClose={() => setSelectText(null)} />
          ) : null}
        </div>
      ) : (
        <div
          className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 overflow-y-auto p-6 text-center"
          data-group-terminal-closed
        >
          <TerminalIcon size={36} className="text-[var(--color-text-tertiary)]" />
          <div className="text-sm font-medium text-[var(--color-text-primary)]">
            {t(statusUnknown ? "groupTerminal.statusUnknown" : "groupTerminal.closedTitle")}
          </div>
          <p className="max-w-sm text-xs leading-5 text-[var(--color-text-secondary)]">
            {t("groupTerminal.closedHint")}
          </p>
          <Button
            type="button"
            disabled={pending !== null || (!entry.loaded && !statusUnknown)}
            onClick={() => {
              setFocusOnConnect(keyboardFocus);
              void start(groupId);
            }}
            data-group-terminal-open
          >
            {t(pending === "start" ? "groupTerminal.opening" : "groupTerminal.open")}
          </Button>
          {failure ? (
            <p role="alert" className="max-w-sm text-xs leading-5 text-red-600 dark:text-red-300">
              {failureText(t, failure)}
            </p>
          ) : null}
          {prepared ? (
            <div className="w-full max-w-md" data-group-terminal-prepared-closed>
              <PreparedCommand
                command={prepared}
                canPaste={false}
                hint="groupTerminal.preparedClosedHint"
                onPaste={() => undefined}
                onDiscard={() => discardPrepared(groupId)}
              />
            </div>
          ) : null}
        </div>
      )}
    </div>
  );
}

function PreparedCommand({
  command,
  canPaste,
  hint,
  onPaste,
  onDiscard,
}: {
  command: string;
  canPaste: boolean;
  /** Why and when to paste, or why not yet. */
  hint: string;
  onPaste: () => void;
  onDiscard: () => void;
}) {
  const { t } = useTranslation("chat");
  return (
    <div
      className="flex flex-none flex-wrap items-center gap-2 border-t border-white/10 bg-[#16181b] px-3 py-2 text-left text-xs text-slate-200"
      data-group-terminal-prepared
    >
      {/* A phone has no hover title: the whole command wraps here, scrolling when long. */}
      <code className="max-h-24 min-w-0 flex-1 overflow-y-auto whitespace-pre-wrap break-all font-mono">
        {command}
      </code>
      <Button
        type="button"
        size="sm"
        variant="secondary"
        disabled={!canPaste}
        onPointerDown={keepFocus}
        onMouseDown={keepFocus}
        onClick={onPaste}
        data-group-terminal-paste
      >
        {t("groupTerminal.paste")}
      </Button>
      {/* Light text on the dark bar, so an enabled Discard does not read as disabled. */}
      <Button
        type="button"
        size="sm"
        variant="ghost"
        className="text-slate-200 hover:bg-white/10 hover:text-white"
        onClick={onDiscard}
      >
        {t("groupTerminal.discard")}
      </Button>
      <p className="basis-full text-[11px] leading-4 text-slate-400">{t(hint)}</p>
    </div>
  );
}

/** Takes pasted text when the page cannot read the clipboard, laid out like a brought command. */
function PasteBox({
  value,
  canPaste,
  onChange,
  onPaste,
  onDiscard,
}: {
  value: string;
  canPaste: boolean;
  onChange: (value: string) => void;
  onPaste: () => void;
  onDiscard: () => void;
}) {
  const { t } = useTranslation("chat");
  return (
    <div
      className="flex flex-none flex-wrap items-center gap-2 border-t border-white/10 bg-[#16181b] px-3 py-2 text-left text-xs text-slate-200"
      data-group-terminal-paste-box
    >
      {/* 16px on a phone: a smaller field makes iOS zoom in when it takes focus. */}
      <textarea
        autoFocus
        rows={2}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        aria-label={t("groupTerminal.pasteClipboard")}
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        className="max-h-24 min-w-0 flex-1 resize-none rounded-md border border-white/15 bg-black/30 px-2 py-1.5 font-mono text-base text-slate-100 focus-visible:outline-2 focus-visible:outline-white/60 sm:text-xs"
      />
      <Button
        type="button"
        size="sm"
        variant="secondary"
        disabled={!canPaste || !value}
        onClick={onPaste}
        data-group-terminal-paste-box-submit
      >
        {t("groupTerminal.paste")}
      </Button>
      <Button
        type="button"
        size="sm"
        variant="ghost"
        className="text-slate-200 hover:bg-white/10 hover:text-white"
        onClick={onDiscard}
      >
        {t("groupTerminal.discard")}
      </Button>
      <p className="basis-full text-[11px] leading-4 text-slate-400">
        {t("groupTerminal.pasteBoxHint")}
      </p>
    </div>
  );
}

/** Recent output as plain text over the terminal, so a phone's own selection and Copy work. */
function SelectTextView({ text, onClose }: { text: string; onClose: () => void }) {
  const { t } = useTranslation("chat");
  const textRef = useRef<HTMLPreElement | null>(null);
  const [copied, setCopied] = useState(false);
  // The top dialog: Escape closes this view rather than the terminal pane around it, and Tab
  // stays out of the terminal it covers.
  const { modalRef } = useModalA11y(true, onClose);
  // Opens at the newest output, where the terminal was.
  useLayoutEffect(() => {
    const element = textRef.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, []);
  return (
    <div
      ref={modalRef}
      className="absolute inset-0 z-30 flex flex-col bg-[#111214] text-slate-100"
      role="dialog"
      aria-label={t("groupTerminal.selectText")}
      data-group-terminal-select-view
    >
      <div className="flex flex-none flex-wrap items-center gap-2 border-b border-white/10 bg-[#16181b] px-3 py-2 text-xs">
        <span className="min-w-0 flex-1 text-slate-300">{t("groupTerminal.selectTextNote")}</span>
        <Button
          type="button"
          size="sm"
          variant="secondary"
          disabled={!text.trim()}
          onClick={() => void copyTextToClipboard(text).then(setCopied)}
          data-group-terminal-copy-all
        >
          {copied ? t("common:copied") : t("groupTerminal.copyAll")}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="text-slate-200 hover:bg-white/10 hover:text-white"
          onClick={onClose}
        >
          {t("common:done")}
        </Button>
      </div>
      <pre
        ref={textRef}
        className="min-h-0 flex-1 select-text overflow-auto whitespace-pre-wrap break-all px-3 py-2 font-mono text-[13px] leading-snug"
      >
        {text}
      </pre>
    </div>
  );
}
