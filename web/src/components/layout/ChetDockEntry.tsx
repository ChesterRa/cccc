import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { ChetHead } from "../../features/chet/ChetHead";
import { chetDimTipKey, type ChetDim } from "../../features/chet/chetLifecycle";
import { useChetAttention } from "../../features/chet/useChetAttention";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { classNames } from "../../utils/classNames";
import { AlertIcon } from "../Icons";
import { toolRowNarrow } from "./toolRowWidth";

/**
 * Chet's half of the sidebar's tool row: its head, name and its own state (working, needs you,
 * unattended, unread). A call never shows here, whoever it talks to. Compact keeps only the head,
 * with the state in the tooltip, when the row gives its width to a running call. As half of the
 * idle row it fills its column and centres its head and name, as the voice entry beside it does;
 * alone in the phone drawer it starts at the left.
 */
export function ChetDockEntry({
  controller,
  chetWorking = false,
  chetAttention = false,
  chetUnread = false,
  chetDim = null,
  compact = false,
  half = false,
  onOpen,
}: {
  controller: CodexVoiceSessionController;
  chetWorking?: boolean;
  chetAttention?: boolean;
  chetUnread?: boolean;
  /** Chet is not running: its head dims like a member's, the tooltip says why. */
  chetDim?: ChetDim | null;
  compact?: boolean;
  half?: boolean;
  onOpen: () => void;
}) {
  const { t } = useTranslation(["layout", "modals", "actors"]);
  const unattended = useUnattendedStore((state) => state.unattended?.enabled === true);
  const refreshUnattended = useUnattendedStore((state) => state.refresh);
  useEffect(() => {
    void refreshUnattended();
    // Another browser may have changed the mode; read it again when this page shows.
    const onVisible = () => {
      if (document.visibilityState === "visible") void refreshUnattended();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [refreshUnattended]);
  // Chet's own reasons only: a call's errors and playback belong to the call.
  const attention = useChetAttention(controller, chetAttention);
  const working = chetWorking || controller.analystWorking;
  const unattendedLabel = unattended ? t("modals:chet.unattendedOn") : "";
  // Idle needs no word: the head shows work and the alert mark a problem; "Global assistant"
  // stays in the tooltip rather than cut short in a narrow row.
  const state = attention
    ? t("layout:codexVoiceAttention")
    : working
      ? t("modals:chet.state.working")
      : "";
  // Not running is the head's to show (dimmed); its word goes only in the tooltip.
  const dimLabel = chetDim ? t(chetDimTipKey(chetDim)) : "";
  const status = [
    dimLabel,
    unattendedLabel,
    state || (unattendedLabel || dimLabel ? "" : t("modals:chet.subtitle")),
  ]
    .filter(Boolean)
    .join(" · ");
  const unreadLabel = chetUnread ? t("modals:chet.unread") : "";
  const title = ["Chet", status, unreadLabel].filter(Boolean).join(" · ");
  const label = [t("modals:chet.open"), unreadLabel].filter(Boolean).join(" · ");
  const head = (
    <span
      className="relative flex h-8 min-h-[32px] w-8 min-w-[32px] flex-none items-center justify-center rounded-xl bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]"
      data-chet-mark
    >
      {attention ? (
        <AlertIcon size={17} />
      ) : (
        <ChetHead
          size={32}
          working={working}
          className={chetDim ? "opacity-[0.45] grayscale" : undefined}
        />
      )}
      {chetUnread ? (
        <span
          aria-hidden="true"
          data-chet-unread
          data-status-dot="neutral"
          className="absolute left-0.5 top-0.5 h-2 w-2 rounded-full bg-[var(--color-accent-primary)]"
        />
      ) : null}
    </span>
  );
  return (
    <button
      type="button"
      onClick={onOpen}
      className={classNames(
        "flex min-w-0 cursor-pointer items-center rounded-xl text-left outline-none transition-colors hover:bg-[var(--glass-tab-bg-hover)] focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]",
        compact
          ? "flex-none p-1"
          : half
            ? "w-full justify-center gap-2 px-1 py-1"
            : "flex-1 gap-2.5 px-1.5 py-1",
      )}
      aria-label={label}
      title={title}
      data-chet-dock-entry={compact ? "compact" : "full"}
    >
      {head}
      {compact ? null : (
        // A narrow tool row drops both entries' names by one rule (toolRowWidth.ts); the head and
        // the tooltip then name Chet.
        <span className={classNames("block min-w-0", toolRowNarrow.hide)}>
          <span className="block truncate text-xs font-semibold text-[var(--color-text-primary)]">
            Chet
          </span>
          {/* Unattended has its own line, so a long state never cuts it off; a half too narrow
              for either word ends it with an ellipsis, and the tooltip has both. */}
          {unattendedLabel ? (
            <span
              data-chet-unattended
              className="mt-0.5 block truncate text-xs text-[var(--color-text-secondary)]"
            >
              {unattendedLabel}
            </span>
          ) : null}
          {state ? (
            <span className="mt-0.5 block truncate text-xs text-[var(--color-text-muted)]">
              {state}
            </span>
          ) : null}
        </span>
      )}
    </button>
  );
}
