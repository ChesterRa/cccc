import type { ConnectDeliveryStatus } from "../../types";
import { useTranslation } from "react-i18next";
import { classNames } from "../../utils/classNames";
import { useModalA11y } from "../../hooks/useModalA11y";
import { ModalFrame } from "./ModalFrame";
import { CHET_PRINCIPAL } from "../../utils/chetIdentity";
import { deliveryReasonText } from "../../utils/deliveryReasonText";

const RECIPIENT_ACTION =
  "rounded-lg border border-[var(--glass-border-subtle)] px-2.5 py-1.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] disabled:opacity-50";

export interface RecipientError {
  runtime: string;
  detail?: string;
  onViewTerminal?: () => void;
  onSwitch?: () => void;
}

export interface RecipientEntry {
  id: string;
  label?: string;
  cleared: boolean;
  deliveryState: string;
  deliveryReason?: string;
  deliveryReasonCode?: string;
  deliveryEvidence?: string;
  waitingReason?: string;
  read: boolean;
  replied: boolean;
  replyRequested: boolean;
  cancelled: boolean;
}

function waitingReasonKey(reason: string): string {
  switch (reason) {
    case "group_paused":
      return "recipients.waitingReason.groupPaused";
    case "group_stopped":
      return "recipients.waitingReason.groupStopped";
    case "member_disabled":
      return "recipients.waitingReason.memberDisabled";
    case "runtime_switch":
      return "recipients.waitingReason.runtimeSwitch";
    case "not_submitted":
      return "recipients.waitingReason.notSubmitted";
    default:
      return "recipients.deliveryWaiting";
  }
}

export interface RecipientsModalProps {
  isOpen: boolean;
  isDark: boolean;
  toLabel: string;
  statusKind: "delivery" | "read" | "reply";
  entries: RecipientEntry[];
  disabledMailRecipients?: ReadonlySet<string>;
  currentErrors?: ReadonlyMap<string, RecipientError>;
  messageMode: "send" | "request_reply" | "mail";
  busyAction: string;
  remoteDelivery?: ConnectDeliveryStatus;
  remoteCancellation?: ConnectDeliveryStatus;
  canCancelReply: boolean;
  onDeliver: (actorId: string, forceAmbiguous: boolean) => void;
  onCancelReply: () => void;
  onClose: () => void;
}

export function RecipientsModal({
  isOpen,
  isDark,
  toLabel,
  statusKind,
  entries,
  disabledMailRecipients,
  currentErrors,
  messageMode,
  busyAction,
  remoteDelivery,
  remoteCancellation,
  canCancelReply,
  onDeliver,
  onCancelReply,
  onClose,
}: RecipientsModalProps) {
  const { t } = useTranslation(["modals", "chat"]);
  const { modalRef } = useModalA11y(isOpen, onClose);
  if (!isOpen) return null;

  const isReply = statusKind === "reply";
  const isRead = statusKind === "read";
  const titleText = isReply
    ? t("recipients.replyStatus")
    : isRead
      ? t("recipients.recipients")
      : t("recipients.deliveryStatus");

  const deliveryLabel = (entry: RecipientEntry): string => {
    if (remoteDelivery) return t(`chat:connectDelivery.${remoteDelivery.state}`);
    if (entry.deliveryState === "accepted") {
      if (entry.deliveryEvidence === "terminal_written") {
        return t("recipients.deliveryTerminalWritten");
      }
      if (entry.deliveryEvidence === "channel_accepted") {
        return t("recipients.deliveryChannelAccepted");
      }
      return t("recipients.deliveryAccepted");
    }
    if (entry.deliveryState === "claimed") return t("recipients.deliveryClaimed");
    if (entry.deliveryState === "ambiguous") return t("recipients.deliveryAmbiguous");
    if (entry.waitingReason && !(messageMode === "mail" && entry.read)) {
      return t(waitingReasonKey(entry.waitingReason));
    }
    if (entry.deliveryState === "failed" && !(messageMode === "mail" && entry.read)) {
      return t("recipients.deliveryFailed");
    }
    if (messageMode === "mail") return t("recipients.inInbox");
    return t("recipients.notDelivered");
  };

  const deliverLabel = (entry: RecipientEntry): string => {
    if (entry.deliveryState === "failed" && !entry.waitingReason) return t("recipients.retry");
    if (entry.deliveryState === "ambiguous") return t("recipients.retryAnyway");
    return t("recipients.sendNow");
  };

  const titleContent = (
    <div className="min-w-0 pr-2">
      <div className="text-sm font-semibold truncate text-[var(--color-text-primary)]">
        {titleText}
      </div>
      <div
        className="text-[11px] truncate text-[var(--color-text-muted)] mt-0.5"
        data-recipient-destination
        title={t("recipients.toLabel", { label: toLabel })}
      >
        {t("recipients.toLabel", { label: toLabel })}
      </div>
    </div>
  );

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={onClose}
      titleId="recipients-title"
      title={titleContent}
      closeAriaLabel={t("common:close")}
      panelClassName="w-full min-w-0 max-w-md self-center max-sm:mx-3 max-h-[80vh] sm:max-h-[calc(100dvh-8rem)]"
      modalRef={modalRef}
    >
      <div className="p-4 sm:p-5 overflow-auto flex-1 min-h-0">
        {entries.length > 0 ? (
          <div className="rounded-xl border divide-y border-[var(--glass-border-subtle)] divide-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)]">
            {entries.map((entry) => {
              // Chet's intake is not a Group delivery.
              const chet = entry.id === CHET_PRINCIPAL;
              const offerDelivery =
                !remoteDelivery &&
                entry.id !== "user" &&
                !chet &&
                (messageMode !== "mail" || !entry.read) &&
                !entry.replied &&
                !entry.cancelled &&
                entry.waitingReason !== "member_disabled" &&
                !["accepted", "claimed"].includes(entry.deliveryState);
              const disabled = offerDelivery && disabledMailRecipients?.has(entry.id);
              const error =
                !isRead && !remoteDelivery && !entry.replied && !entry.cancelled
                  ? currentErrors?.get(entry.id)
                  : undefined;
              const actionKey = `deliver:${entry.id}`;
              // An ambiguous delivery counts as handled, but it is not a confirmed success.
              const deliveryUncertain =
                !isReply && !isRead && !remoteDelivery && entry.deliveryState === "ambiguous";
              const confirmedSuccess = entry.cleared && !entry.cancelled && !deliveryUncertain;
              // A symbol needs an image role to carry its name; the cancelled text reads as itself.
              const statusSymbol = entry.cancelled
                ? null
                : isReply
                  ? entry.cleared
                    ? "↩"
                    : "○"
                  : isRead
                    ? entry.cleared
                      ? "✓✓"
                      : "✓"
                    : deliveryUncertain
                      ? "?"
                      : entry.cleared
                        ? "✓"
                        : "○";
              const statusName = isReply
                ? t(entry.cleared ? "recipients.statusReplied" : "recipients.statusReplyPending")
                : isRead
                  ? t(entry.cleared ? "recipients.statusRead" : "recipients.statusReadPending")
                  : deliveryLabel(entry);
              // The cause shows in the reader's language; the daemon's own
              // diagnostic text stays in the hover tip.
              const reasonApplies = ["failed", "ambiguous"].includes(entry.deliveryState);
              const reasonText = reasonApplies
                ? deliveryReasonText(t, entry.deliveryReasonCode, entry.deliveryState)
                : "";
              return (
                <div
                  key={entry.id}
                  data-recipient-row
                  data-recipient-result={confirmedSuccess ? "success" : undefined}
                  className={classNames(
                    "flex items-center justify-between gap-3 px-4 py-3",
                    error && "flex-wrap",
                  )}
                >
                  <div
                    className="min-w-0"
                    data-recipient-summary
                    title={reasonApplies && entry.deliveryReason ? entry.deliveryReason : undefined}
                  >
                    <div
                      className="truncate text-sm font-medium text-[var(--color-text-primary)]"
                      data-recipient-name
                    >
                      {entry.label || entry.id}
                    </div>
                    {chet ? null : (
                      <div className="mt-0.5 text-[11px] text-[var(--color-text-muted)]">
                        {deliveryLabel(entry)}
                        {disabled && <div>{t("recipients.memberDisabled")}</div>}
                      </div>
                    )}
                    {reasonText ? (
                      <p
                        className="mt-1 text-[11px] break-words text-[var(--color-text-secondary)]"
                        data-recipient-reason
                      >
                        {reasonText}
                      </p>
                    ) : null}
                  </div>
                  <div className="flex shrink-0 items-center gap-2" data-recipient-controls>
                    {offerDelivery && !disabled ? (
                      <button
                        type="button"
                        data-lcd-key
                        className={RECIPIENT_ACTION}
                        disabled={Boolean(busyAction)}
                        onClick={() => {
                          const force = entry.deliveryState === "ambiguous";
                          if (force && !window.confirm(t("recipients.retryAmbiguousConfirm"))) {
                            return;
                          }
                          onDeliver(entry.id, force);
                        }}
                      >
                        {busyAction === actionKey ? t("recipients.sending") : deliverLabel(entry)}
                      </button>
                    ) : null}
                    <div
                      className={classNames(
                        "text-sm font-semibold tracking-tight",
                        confirmedSuccess
                          ? "text-emerald-600 dark:text-emerald-400"
                          : "text-[var(--color-text-muted)]",
                      )}
                      role={statusSymbol ? "img" : undefined}
                      aria-label={statusSymbol ? statusName : undefined}
                    >
                      {statusSymbol ?? t("recipients.cancelled")}
                    </div>
                  </div>
                  {error ? (
                    <div className="min-w-0 basis-full border-t border-[var(--glass-border-subtle)] pt-2.5">
                      <div
                        data-status-tone="error"
                        className="text-xs font-medium text-[var(--color-accent-danger)]"
                      >
                        {t("recipients.currentError", { runtime: error.runtime })}
                      </div>
                      {error.detail ? (
                        <p className="mt-1.5 whitespace-pre-wrap text-[13px] leading-5 text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
                          {error.detail}
                        </p>
                      ) : null}
                      {error.onViewTerminal || error.onSwitch ? (
                        <div className="mt-2.5 flex flex-wrap items-center gap-2">
                          {error.onViewTerminal ? (
                            <button
                              type="button"
                              data-lcd-key
                              className={RECIPIENT_ACTION}
                              disabled={!!busyAction}
                              onClick={error.onViewTerminal}
                            >
                              {t("recipients.viewTerminal")}
                            </button>
                          ) : null}
                          {error.onSwitch ? (
                            <button
                              type="button"
                              data-lcd-key
                              className={RECIPIENT_ACTION}
                              disabled={!!busyAction}
                              onClick={error.onSwitch}
                            >
                              {t("recipients.switchRuntime")}
                            </button>
                          ) : null}
                        </div>
                      ) : null}
                    </div>
                  ) : null}
                </div>
              );
            })}
          </div>
        ) : (
          <div className="text-sm py-6 text-center text-[var(--color-text-muted)]">
            {t("recipients.noTracking")}
          </div>
        )}

        <div className="text-[11px] mt-3 text-[var(--color-text-muted)]">
          {remoteDelivery && !isReply
            ? remoteDelivery.error || t(`chat:connectDelivery.${remoteDelivery.state}Hint`)
            : isReply
              ? t("recipients.legendReply")
              : isRead
                ? t("recipients.legendRead")
                : t("recipients.legendDelivery")}
        </div>
        {remoteCancellation ? (
          <p className="mt-3 text-xs text-[var(--color-text-secondary)]" role="status">
            {t(`chat:connectCancellation.${remoteCancellation.state}`)}
            {" · "}
            {remoteCancellation.error ||
              t(`chat:connectCancellation.${remoteCancellation.state}Hint`)}
          </p>
        ) : null}
        {canCancelReply ? (
          <div className="mt-4 border-t border-[var(--glass-border-subtle)] pt-4">
            <button
              type="button"
              data-lcd-key
              className="rounded-lg px-3 py-2 text-sm font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] disabled:opacity-50"
              disabled={Boolean(busyAction)}
              onClick={() => {
                if (window.confirm(t("recipients.cancelReplyConfirm"))) onCancelReply();
              }}
            >
              {busyAction === "cancel-reply"
                ? t("recipients.cancelling")
                : t("recipients.cancelReplyRequest")}
            </button>
          </div>
        ) : null}
      </div>
    </ModalFrame>
  );
}
