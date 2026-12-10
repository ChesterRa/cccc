import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { RefreshCw, MousePointer2 } from "lucide-react";
import { Popover, PopoverContent, PopoverTrigger } from "../ui/popover";
import { CollapseIcon, ExpandIcon, LcdIcon, PlayIcon, VoiceMoreIcon } from "../Icons";
import { framedTouchIconKey, framedTouchKeyGap } from "../ui/toolbarKey";

const button = `flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] disabled:opacity-35 focus-visible:outline-2 ${framedTouchIconKey}`;

export function ActorPaneSizeButton({
  actorTitle,
  onMaximize,
  onRestoreLayout,
  restoreLayout = 4,
  className = button,
}: {
  actorTitle: string;
  onMaximize?: () => void;
  onRestoreLayout?: () => void;
  restoreLayout?: 2 | 4;
  className?: string;
}) {
  const { t } = useTranslation("chat");
  const onClick = onRestoreLayout ?? onMaximize;
  if (!onClick) return null;
  const Icon = onRestoreLayout ? CollapseIcon : ExpandIcon;
  const label = onRestoreLayout
    ? t("workView.restore", { layout: t(`workView.layoutLimit${restoreLayout}`) })
    : t("workView.maximize", { actor: actorTitle });
  return (
    <button
      type="button"
      className={className}
      data-lcd-key
      onClick={onClick}
      title={label}
      aria-label={label}
    >
      <Icon size={14} strokeWidth={2} absoluteStrokeWidth={false} />
    </button>
  );
}

export function ActorQuickControls({
  actorTitle,
  running,
  busy,
  readOnly,
  hasTerminal,
  writable,
  connected,
  connectionFailed,
  canStartNewSession,
  pauseCcccAccess = false,
  retired = false,
  dotsConnected = true,
  unreadCount,
  onInterrupt,
  onLaunch,
  onReconnect,
  onTakeover,
  onNewSession,
  onRestart,
  onStop,
  onEdit,
  onInbox,
  onRemove,
  onMaximize,
  onRestoreLayout,
  restoreLayout,
}: {
  actorTitle: string;
  running: boolean;
  busy: boolean;
  readOnly: boolean;
  hasTerminal: boolean;
  writable: boolean;
  connected: boolean;
  connectionFailed: boolean;
  canStartNewSession: boolean;
  pauseCcccAccess?: boolean;
  /** The runtime is retired: CCCC no longer starts it, and Stop stays available. */
  retired?: boolean;
  dotsConnected?: boolean;
  unreadCount: number;
  onInterrupt: () => void;
  onLaunch: () => void;
  onReconnect: () => void;
  onTakeover: () => void;
  onNewSession: () => void;
  onRestart: () => void;
  onStop: () => void;
  onEdit: () => void;
  onInbox: () => void;
  onRemove: () => void;
  onMaximize?: () => void;
  onRestoreLayout?: () => void;
  restoreLayout?: 2 | 4;
}) {
  const { t } = useTranslation("actors");
  const startLabel = pauseCcccAccess
    ? dotsConnected
      ? "dotsResume"
      : "dotsEnable"
    : "launchAgentLabel";
  const [open, setOpen] = useState(false);
  const openingDialog = useRef(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const item =
    "flex min-h-8 w-full items-center rounded-md px-2 py-1.5 text-left text-xs hover:bg-[var(--glass-tab-bg)] disabled:opacity-35 focus-visible:outline-2";
  const run = (action: () => void, dialog = false) => {
    openingDialog.current = dialog;
    // Give the dialog a stable return target before this menu unmounts.
    if (dialog) triggerRef.current?.focus();
    setOpen(false);
    action();
  };
  return (
    <div
      className={`ml-auto flex shrink-0 items-center @min-[480px]/actor-view:gap-0.5 ${framedTouchKeyGap}`}
      data-actor-quick-controls
    >
      {!readOnly && !running && !retired ? (
        <button
          className={button}
          data-lcd-key
          disabled={busy}
          onClick={onLaunch}
          title={t(startLabel)}
          aria-label={t(startLabel)}
        >
          <PlayIcon size={14} strokeWidth={2} absoluteStrokeWidth={false} />
        </button>
      ) : null}
      {!readOnly && running && hasTerminal ? (
        connectionFailed ? (
          <button
            className={button}
            data-lcd-key
            onClick={onReconnect}
            title={t("reconnect")}
            aria-label={t("reconnect")}
          >
            <LcdIcon icon={RefreshCw} glyph="reload" size={14} />
          </button>
        ) : connected && !writable ? (
          <button
            // Its text shows in a wide pane; on touch screens the 32px frame width would win
            // over the container query, so the stacked variant restores the automatic width.
            className={`${button} @min-[480px]/actor-view:w-auto pointer-coarse:@min-[480px]/actor-view:w-auto @min-[480px]/actor-view:px-1 text-xs`}
            data-lcd-key
            onClick={onTakeover}
            title={t("takeControl")}
            aria-label={t("takeControl")}
          >
            <LcdIcon icon={MousePointer2} glyph="pointer" size={14} />
            <span className="hidden @min-[480px]/actor-view:inline">{t("takeControl")}</span>
          </button>
        ) : (
          <button
            className={`${button} hidden @min-[480px]/actor-view:inline-flex`}
            data-lcd-key
            disabled={!connected || !writable || busy}
            onClick={onInterrupt}
            title={t("sendInterruptTitle")}
            aria-label={t("sendInterruptLabel")}
          >
            ⌃C
          </button>
        )
      ) : null}
      {!readOnly ? (
        <Popover
          open={open}
          onOpenChange={(value) => {
            openingDialog.current = false;
            setOpen(value);
          }}
        >
          <PopoverTrigger asChild>
            <button
              ref={triggerRef}
              className={`${button} relative`}
              data-lcd-key
              title={t("actorControls", { actor: actorTitle })}
              aria-label={t("actorControls", { actor: actorTitle })}
            >
              <VoiceMoreIcon size={15} />
              {unreadCount > 0 ? (
                <span
                  className="absolute right-0 top-0 h-1.5 w-1.5 rounded-full bg-amber-500"
                  data-terminal-unread
                  aria-label={t("unreadMessages", { count: unreadCount })}
                />
              ) : null}
            </button>
          </PopoverTrigger>
          <PopoverContent
            align="end"
            sideOffset={4}
            className="w-48 max-h-[min(440px,70vh,var(--radix-popover-content-available-height))] rounded-xl p-1.5"
            data-lcd-menu
            aria-label={t("actorControls", { actor: actorTitle })}
            onEscapeKeyDown={(event) => event.stopPropagation()}
            onKeyDown={(event) => {
              if (event.key === "Tab") event.stopPropagation();
            }}
            onCloseAutoFocus={(event) => {
              if (openingDialog.current) event.preventDefault();
            }}
          >
            <div className="truncate border-b border-[var(--glass-border-subtle)] px-2 py-1.5 text-xs font-semibold">
              {actorTitle}
            </div>
            {running && hasTerminal ? (
              <button
                className={item}
                disabled={!connected || !writable || busy}
                onClick={() => run(onInterrupt)}
              >
                {t("sendInterruptLabel")}
              </button>
            ) : null}
            {!running && !retired ? (
              <button className={item} disabled={busy} onClick={() => run(onLaunch)}>
                {t(startLabel)}
              </button>
            ) : null}
            {canStartNewSession && !retired ? (
              <button className={item} disabled={busy} onClick={() => run(onNewSession)}>
                {t("newSession")}
              </button>
            ) : null}
            {running && !pauseCcccAccess && !retired ? (
              <button className={item} disabled={busy} onClick={() => run(onRestart)}>
                {t("relaunch")}
              </button>
            ) : null}
            <button className={item} disabled={busy} onClick={() => run(onEdit, true)}>
              {t("editAgentConfig")}
            </button>
            <button className={item} onClick={() => run(onInbox, true)}>
              {t("inbox")}
              {unreadCount > 0 ? ` · ${unreadCount > 99 ? "99+" : unreadCount}` : ""}
            </button>
            <div className="my-1 border-t border-[var(--glass-border-subtle)]" />
            {running ? (
              <button
                className={item}
                disabled={busy}
                title={pauseCcccAccess ? t("dotsPauseHint") : undefined}
                onClick={() => run(onStop)}
              >
                {t(pauseCcccAccess ? "dotsPause" : "quitAgent")}
              </button>
            ) : null}
            <button
              className={`${item} destructive-key text-rose-600 dark:text-rose-400`}
              disabled={busy}
              onClick={() => run(onRemove)}
            >
              {t("removeAgent")}
            </button>
          </PopoverContent>
        </Popover>
      ) : null}
      <ActorPaneSizeButton
        actorTitle={actorTitle}
        onMaximize={onMaximize}
        onRestoreLayout={onRestoreLayout}
        restoreLayout={restoreLayout}
      />
    </div>
  );
}
