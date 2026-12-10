import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { ChetHead } from "../../features/chet/ChetHead";
import { useChetAttention } from "../../features/chet/useChetAttention";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { classNames } from "../../utils/classNames";
import { AlertIcon } from "../Icons";

/**
 * Chet's half of the sidebar's tool row: its head, name and its own state (working, needs you,
 * unattended, unread). A call never shows here, whoever it talks to. Compact keeps only the head,
 * with the state in the tooltip, when the row gives its width to a running call.
 */
export function ChetDockEntry({
  controller,
  chetWorking = false,
  chetAttention = false,
  chetUnread = false,
  compact = false,
  onOpen,
}: {
  controller: CodexVoiceSessionController;
  chetWorking?: boolean;
  chetAttention?: boolean;
  chetUnread?: boolean;
  compact?: boolean;
  onOpen: () => void;
}) {
  const { t } = useTranslation(["layout", "modals"]);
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
  const status = [unattendedLabel, state || (unattendedLabel ? "" : t("modals:chet.subtitle"))]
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
      {attention ? <AlertIcon size={17} /> : <ChetHead size={32} working={working} />}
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
        "flex min-w-0 cursor-pointer items-center gap-2.5 rounded-xl text-left outline-none transition-colors hover:bg-[var(--glass-tab-bg-hover)] focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]",
        compact ? "flex-none p-1" : "flex-1 px-1.5 py-1",
      )}
      aria-label={label}
      title={title}
      data-chet-dock-entry={compact ? "compact" : "full"}
    >
      {head}
      {compact ? null : (
        // In the narrowest sidebar the voice key leaves Chet no room for words; the head and the
        // tooltip then name it, rather than a lone ellipsis.
        <span className="@container/chet-entry block min-w-0 flex-1">
          <span className="block @max-[2rem]/chet-entry:hidden">
            <span className="block truncate text-xs font-semibold text-[var(--color-text-primary)]">
              Chet
            </span>
            {/* Unattended has its own line, so a long state never cuts it off. */}
            {unattendedLabel ? (
              <span
                data-chet-unattended
                className="mt-0.5 block text-xs text-[var(--color-text-secondary)]"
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
        </span>
      )}
    </button>
  );
}
