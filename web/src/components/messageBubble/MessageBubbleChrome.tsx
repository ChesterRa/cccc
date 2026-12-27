import { runtimeConfirmationKeys } from "../../utils/runtimeConfirmationKeys";
import type { ReplyAttention } from "../../utils/currentReplyErrors";
import { useStartupInputDelay } from "../../hooks/useStartupInputWaiting";
import { useTranslation } from "react-i18next";
import type { ChatMessageData, LedgerEvent } from "../../types";
import { CHET_PRINCIPAL } from "../../utils/chetIdentity";
import { classNames } from "../../utils/classNames";
import { CHET_WAIT_EXPIRED_REASON, deliveryReasonText } from "../../utils/deliveryReasonText";
import {
  webModelDeliveryDetailText,
  type WebModelDeliveryStatus,
} from "../../utils/webModelDeliveryStatus";
import {
  GroupDeliveryRecovery,
  WebModelDeliveryRecovery,
} from "../webModel/WebModelDeliveryRecovery";

// A framed label in the status tone: no fill, no rounding.
const STATUS_LABEL_CLASS =
  "inline-flex min-w-0 max-w-full items-center gap-1.5 border px-2 py-0.5 text-xs font-semibold tracking-tight";
// A reply still owed reads like any status; one cancelled without a reply steps back.
const OBLIGATION_TONE = { replied: "ok", open: "neutral", closed: "muted" } as const;
// A label that names members wraps on a narrow row instead of cutting a name off.
const NAMED_TEXT_CLASS = "min-w-0 whitespace-normal break-words";

function TerminalWaitButton({
  groupId,
  id,
  generation,
  name,
  open,
}: {
  groupId: string;
  id: string;
  generation: string;
  name: string;
  open: () => void;
}) {
  const { t } = useTranslation("chat");
  if (!useStartupInputDelay(groupId, id, generation)) return null;
  return (
    <button
      type="button"
      className={classNames("touch-target-sm", STATUS_LABEL_CLASS)}
      data-status-tone="warning"
      title={t("runtimeDockOpenTerminal", { name })}
      onClick={open}
    >
      <span className={NAMED_TEXT_CLASS}>{t("memberTerminalNotReady", { label: name })}</span>
    </button>
  );
}

export function MessageFooter({
  readOnly,
  obligationSummary,
  visibleReadStatusEntries,
  replyAttention,
  webModelDeliveryStatus,
  browserRecipientIds = [],
  readPreviewEntries,
  readPreviewOverflow,
  displayNameMap,
  isDark,
  onShowRecipients,
  event,
}: {
  readOnly?: boolean;
  obligationSummary: { replied: number; cancelled: number; total: number } | null;
  visibleReadStatusEntries: readonly (readonly [string, boolean])[];
  replyAttention?: ReplyAttention;
  webModelDeliveryStatus?: WebModelDeliveryStatus;
  /** The message's browser Web Model recipients in recipient order; from two on, each
   *  Web Model result names its member. */
  browserRecipientIds?: readonly string[];
  readPreviewEntries: readonly (readonly [string, boolean])[];
  readPreviewOverflow: number;
  displayNameMap: Map<string, string>;
  isDark: boolean;
  onShowRecipients?: () => void;
  event: LedgerEvent;
}) {
  const { t } = useTranslation(["chat", "common"]);
  // Without a way to the recipient list, as in a list of several Groups, the status is text.
  const statusStatic = readOnly || !onShowRecipients;

  const renderRecipientStatus = () => (
    <div className="flex min-w-0 items-center gap-2">
      {readPreviewEntries.map(([id, cleared]) => (
        <span key={id} className="inline-flex min-w-0 items-center gap-1">
          <span className="max-w-[10ch] truncate">{displayNameMap.get(id) || id}</span>
          <span
            className={classNames(
              "text-xs font-semibold tracking-tight",
              cleared ? "text-[var(--color-text-primary)]" : "text-[var(--color-text-tertiary)]",
            )}
            aria-label={cleared ? t("read") : t("pending")}
          >
            {cleared ? "✓✓" : "✓"}
          </span>
        </span>
      ))}
      {readPreviewOverflow > 0 ? (
        <span className={classNames("text-xs", "text-[var(--color-text-tertiary)]")}>
          +{readPreviewOverflow}
        </span>
      ) : null}
    </div>
  );

  const connectDelivery =
    event._connect_delivery ??
    ((event.data as ChatMessageData | undefined)?.dst_instance_id
      ? { state: "queued" as const }
      : undefined);
  const connectCancellation = event._connect_cancellation;
  // Mail stays in the Inbox whatever became of an extra push. A Web Model shows
  // its own delivery above, with its way to recover.
  const isMail = (event.data as ChatMessageData | undefined)?.message_mode === "mail";
  const undelivered = Object.entries(isMail ? {} : (event._obligation_status ?? {})).filter(
    ([id, status]) =>
      status.delivery_state === "failed" &&
      !status.waiting_reason &&
      id !== webModelDeliveryStatus?.actorId,
  );
  // Chet is addressed alone. CCCC proved this request never reached it, so the
  // whole outcome is shown, not only a reason on hover.
  // Older receipts carry the code as their reason.
  const chetNotSent = undelivered.some(
    ([id, status]) =>
      id === CHET_PRINCIPAL &&
      (status.delivery_reason_code === CHET_WAIT_EXPIRED_REASON ||
        status.delivery_reason === CHET_WAIT_EXPIRED_REASON),
  );
  const undeliveredLabel = chetNotSent
    ? t("chetRequestNotSent")
    : undelivered.length
      ? t("deliveryFailedFor", {
          names: undelivered.map(([id]) => displayNameMap.get(id) || id).join(", "),
        })
      : "";
  // Only a recognized cause gets a hover tip; the recipient list keeps the
  // daemon's diagnostic text.
  const undeliveredReason = chetNotSent
    ? undefined
    : undelivered
        .map(([, status]) => deliveryReasonText(t, status.delivery_reason_code, "failed"))
        .find(Boolean) || undefined;
  const undeliveredTextClass = chetNotSent ? "min-w-0 whitespace-normal" : "truncate";
  const deliveryDetail = webModelDeliveryDetailText(
    t,
    String(webModelDeliveryStatus?.detail || ""),
  );
  // With several browser Web Model recipients, the row's Web Model record is one member's: it
  // names that member, and each member whose own delivery is unverified is named once, in
  // recipient order. One member's record says nothing about another member's browser, and a
  // record whose member is not among these recipients is left out rather than given a name.
  const groupDelivery = browserRecipientIds.length >= 2;
  const recipientStatus = event._obligation_status ?? {};
  const deliveryActorId = webModelDeliveryStatus?.actorId || "";
  const deliveryName = displayNameMap.get(deliveryActorId) || deliveryActorId;
  const deliveryUnverified = webModelDeliveryStatus?.state === "ambiguous";
  const unverified = groupDelivery
    ? browserRecipientIds.filter(
        (id) =>
          recipientStatus[id]?.delivery_state === "ambiguous" ||
          (deliveryUnverified && id === deliveryActorId),
      )
    : [];
  // A member named as unverified gets no second label: an unverified record joins that label,
  // and a step proved for the same member does not outweigh it.
  const deliveryShown =
    Boolean(webModelDeliveryStatus) &&
    (!groupDelivery ||
      (browserRecipientIds.includes(deliveryActorId) && !unverified.includes(deliveryActorId)));
  // Only a plain browser submission, with every browser recipient's delivery accepted, speaks
  // for them all.
  const deliveryNamed =
    groupDelivery &&
    !(
      webModelDeliveryStatus?.state === "submitted" &&
      browserRecipientIds.includes(deliveryActorId) &&
      browserRecipientIds.every((id) => recipientStatus[id]?.delivery_state === "accepted")
    );
  const deliveryLabel = webModelDeliveryStatus
    ? deliveryNamed
      ? t("webModelDelivery.forMembers", {
          label: t(`webModelDelivery.${webModelDeliveryStatus.state}`),
          names: deliveryName,
        })
      : t(`webModelDelivery.${webModelDeliveryStatus.state}`)
    : "";
  const unverifiedLabel = unverified.length
    ? t("webModelDelivery.forMembers", {
        label: t("webModelDelivery.ambiguous"),
        names: unverified.map((id) => displayNameMap.get(id) || id).join(", "),
      })
    : "";
  // The record explains only its own member, so beside another name it says whose it is.
  const unverifiedDetail =
    deliveryUnverified && deliveryDetail && unverified.includes(deliveryActorId)
      ? unverified.length === 1
        ? deliveryDetail
        : t("webModelDelivery.detailFor", { actor: deliveryName, detail: deliveryDetail })
      : undefined;
  // Tones, not palette colours: the waiting colour is kept for what waits on the user.
  const deliveryTone =
    webModelDeliveryStatus?.state === "failed"
      ? "error"
      : webModelDeliveryStatus?.state === "submitted" || webModelDeliveryStatus?.state === "bound"
        ? "ok"
        : "muted";
  // A cancellation closes an obligation without a reply, so it must not look like one.
  const obligationState = obligationSummary
    ? obligationSummary.replied >= obligationSummary.total
      ? "replied"
      : obligationSummary.replied + obligationSummary.cancelled >= obligationSummary.total
        ? "closed"
        : "open"
    : null;
  const attention =
    !statusStatic && (!obligationState || obligationState === "open") ? replyAttention : undefined;
  const currentError = attention?.errors?.length
    ? t("replyMemberError", {
        names: attention.errors.map((id) => displayNameMap.get(id) || id).join(", "),
      })
    : undefined;
  const errorMark = currentError ? (
    <span
      aria-hidden="true"
      className="text-sm font-bold leading-none text-[var(--color-accent-warning)]"
    >
      !
    </span>
  ) : null;
  const obligationText = obligationSummary
    ? `${t("reply")} ${obligationSummary.replied}/${obligationSummary.total}${
        obligationSummary.cancelled
          ? ` · ${t("replyCancelledCount", { cancelled: obligationSummary.cancelled })}`
          : ""
      }`
    : "";
  const allRead =
    visibleReadStatusEntries.length > 0 &&
    visibleReadStatusEntries.every(([_, cleared]) => cleared);
  const hasStatus = Boolean(
    connectDelivery ||
    connectCancellation ||
    deliveryShown ||
    unverified.length > 0 ||
    undelivered.length > 0 ||
    attention?.confirmations?.length ||
    attention?.startup?.length ||
    currentError ||
    obligationSummary ||
    visibleReadStatusEntries.length > 0,
  );
  if (!hasStatus) return null;

  return (
    <div
      data-message-footer
      className={classNames(
        "mt-1 flex w-full min-w-0 flex-wrap items-center gap-2 px-1 text-xs",
        !!attention?.startup?.length && "has-[>div:empty]:hidden",
        event.by === "user" ? "flex-row-reverse" : "justify-start",
        "text-[var(--color-text-tertiary)]",
      )}
    >
      <div
        className={classNames(
          "flex min-w-0 flex-wrap items-center gap-1.5",
          event.by === "user" ? "mr-auto" : "ml-auto",
        )}
      >
        {connectDelivery ? (
          <span
            className={STATUS_LABEL_CLASS}
            data-status-tone={connectDelivery.state === "failed" ? "error" : "muted"}
            title={connectDelivery.error || t(`connectDelivery.${connectDelivery.state}Hint`)}
          >
            {t(`connectDelivery.${connectDelivery.state}`)}
          </span>
        ) : null}
        {connectCancellation ? (
          <span
            className={STATUS_LABEL_CLASS}
            data-status-tone="muted"
            title={
              connectCancellation.error || t(`connectCancellation.${connectCancellation.state}Hint`)
            }
          >
            {t(`connectCancellation.${connectCancellation.state}`)}
          </span>
        ) : null}
        {webModelDeliveryStatus && deliveryShown ? (
          <span
            className={STATUS_LABEL_CLASS}
            data-status-tone={deliveryTone}
            title={deliveryDetail || undefined}
          >
            {webModelDeliveryStatus.state === "submitting" ? (
              <span
                className="h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-current"
                data-status-motion="working"
                aria-hidden="true"
              />
            ) : null}
            <span className={deliveryNamed ? NAMED_TEXT_CLASS : "truncate"}>{deliveryLabel}</span>
          </span>
        ) : null}
        {webModelDeliveryStatus && !groupDelivery ? (
          <WebModelDeliveryRecovery
            groupId={event.group_id}
            status={webModelDeliveryStatus}
            actorLabel={
              displayNameMap.get(webModelDeliveryStatus.actorId) || webModelDeliveryStatus.actorId
            }
            isDark={isDark}
            readOnly={readOnly}
          />
        ) : null}
        {unverified.length > 0 ? (
          <span
            className={STATUS_LABEL_CLASS}
            data-status-tone="muted"
            data-delivery-unverified
            title={unverifiedDetail}
          >
            <span className={NAMED_TEXT_CLASS}>{unverifiedLabel}</span>
          </span>
        ) : null}
        {unverified.map((id) => (
          <GroupDeliveryRecovery
            key={id}
            actorId={id}
            actorLabel={displayNameMap.get(id) || id}
            eventId={event.id}
            groupId={event.group_id}
            status={webModelDeliveryStatus}
            readOnly={readOnly}
            isDark={isDark}
          />
        ))}
        {undelivered.length > 0 ? (
          statusStatic ? (
            <span className={STATUS_LABEL_CLASS} data-status-tone="error" data-delivery-failed>
              <span aria-hidden="true" data-delivery-mark />
              <span className={undeliveredTextClass}>{undeliveredLabel}</span>
            </span>
          ) : (
            <button
              type="button"
              className={classNames("touch-target-sm text-left", STATUS_LABEL_CLASS)}
              data-status-tone="error"
              data-delivery-failed
              title={undeliveredReason}
              onClick={onShowRecipients}
            >
              <span aria-hidden="true" data-delivery-mark />
              <span className={undeliveredTextClass}>{undeliveredLabel}</span>
            </button>
          )
        ) : null}
        {attention?.startup?.map((entry) => (
          <TerminalWaitButton
            key={entry.id}
            groupId={event.group_id ?? ""}
            name={displayNameMap.get(entry.id) || entry.id}
            {...entry}
          />
        ))}
        {attention?.confirmations?.map(({ id, runtime, paused, open }) => {
          const keys = runtimeConfirmationKeys(runtime);
          const label = displayNameMap.get(id) || id;
          return (
            <button
              key={id}
              type="button"
              className={classNames("touch-target-sm", STATUS_LABEL_CLASS)}
              data-status-tone="warning"
              onClick={open}
              title={
                paused
                  ? t("runtimeDockOpenTerminal", { name: label })
                  : t(`actors:${keys.openTerminal}`)
              }
            >
              <span className={classNames(NAMED_TEXT_CLASS, paused && "text-balance")}>
                {paused
                  ? t("messageWaitingForStartup", { label, reason: t(`actors:${paused}`) })
                  : t(`actors:${keys.required}`, { label })}
              </span>
            </button>
          );
        })}
        {obligationSummary ? (
          statusStatic ? (
            <div
              className={STATUS_LABEL_CLASS}
              data-status-tone={OBLIGATION_TONE[obligationState!]}
              data-obligation-state={obligationState}
            >
              <span className="text-xs font-semibold tracking-tight">{obligationText}</span>
            </div>
          ) : (
            <button
              type="button"
              className={classNames("touch-target-sm", STATUS_LABEL_CLASS)}
              data-status-tone={OBLIGATION_TONE[obligationState!]}
              data-obligation-state={obligationState}
              onClick={onShowRecipients}
              title={currentError}
              aria-label={[
                t(
                  obligationSummary.cancelled
                    ? "showObligationStatusCancelled"
                    : "showObligationStatusCounts",
                  {
                    replied: obligationSummary.replied,
                    cancelled: obligationSummary.cancelled,
                    total: obligationSummary.total,
                  },
                ),
                currentError,
              ]
                .filter(Boolean)
                .join(" · ")}
            >
              {errorMark}
              <span className="text-xs font-semibold tracking-tight">{obligationText}</span>
            </button>
          )
        ) : currentError ? (
          <button
            type="button"
            className={classNames("touch-target-sm", STATUS_LABEL_CLASS)}
            data-status-tone="neutral"
            onClick={onShowRecipients}
            title={currentError}
            aria-label={currentError}
          >
            {errorMark}
            <span>{t("memberError")}</span>
          </button>
        ) : visibleReadStatusEntries.length > 0 ? (
          statusStatic ? (
            <div className={STATUS_LABEL_CLASS} data-status-tone={allRead ? "ok" : "muted"}>
              {renderRecipientStatus()}
            </div>
          ) : (
            <button
              type="button"
              className={classNames("touch-target-sm", STATUS_LABEL_CLASS)}
              data-status-tone={allRead ? "ok" : "muted"}
              onClick={onShowRecipients}
              aria-label={t("showRecipientStatus")}
            >
              {renderRecipientStatus()}
            </button>
          )
        ) : null}
      </div>
    </div>
  );
}
