import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ClockIcon } from "../../components/Icons";
import type { SnoozeTarget } from "../../services/api/pendingReplies";
import { useUIStore } from "../../stores/useUIStore";
import { snoozeTimeText, writeSnooze, type SnoozedRow } from "./snooze";
import { SnoozeMenu } from "./SnoozeMenu";

function SnoozedRowView({
  row,
  onOpenMessage,
  onOpenTaskDetails,
  onRefresh,
}: {
  row: SnoozedRow;
  onOpenMessage: (groupId: string, eventId: string) => void;
  onOpenTaskDetails: (groupId: string, taskId: string) => void;
  onRefresh: () => void;
}) {
  const { t, i18n } = useTranslation("layout");
  const [busy, setBusy] = useState(false);
  const { item, task, groupId } = row;
  const language = i18n.resolvedLanguage || i18n.language || "en";
  const when = snoozeTimeText(new Date(item.until), new Date(), language, t);
  const target: SnoozeTarget =
    item.kind === "task" && task
      ? { kind: "task", id: item.id, rev: task.rev }
      : { kind: "request", id: item.id };
  const titleId = `snoozed-${groupId}-${item.kind}-${item.id}`;

  const wake = async () => {
    if (busy) return;
    setBusy(true);
    const { result } = await writeSnooze(groupId, target, null, item.until, onRefresh);
    setBusy(false);
    useUIStore
      .getState()
      .showNotice({
        message: t(
          result === "done"
            ? "snoozeWoken"
            : result === "changed"
              ? "snoozeChanged"
              : "snoozeWakeFailed",
        ),
      });
  };

  return (
    <div className="flex min-w-0 items-center gap-3" data-snoozed-item={item.id}>
      <button
        type="button"
        className="flex min-h-10 min-w-0 flex-1 flex-col items-start gap-0.5 text-left text-sm sm:flex-initial"
        onClick={() =>
          item.kind === "task"
            ? onOpenTaskDetails(groupId, item.id)
            : onOpenMessage(groupId, item.id)
        }
      >
        <span id={titleId} className="flex min-w-0 max-w-full items-center gap-2">
          {item.kind === "task" ? (
            <span className="shrink-0 font-mono text-xs text-[var(--color-text-tertiary)]">
              {item.id}
            </span>
          ) : (
            <span
              className="max-w-[7rem] shrink-0 truncate text-xs text-[var(--color-text-secondary)] sm:max-w-[10rem]"
              title={item.byName !== item.by ? item.by : undefined}
            >
              {item.byName}
            </span>
          )}
          <span className="min-w-0 truncate font-medium text-[var(--color-text-primary)]">
            {item.kind === "task" ? task?.title || item.id : (item.preview ?? t("snoozedNoText"))}
          </span>
        </span>
        <span className="flex min-w-0 max-w-full items-center gap-1 text-xs text-[var(--color-text-secondary)]">
          <span className="min-w-0 truncate">{row.groupTitle}</span>
          <span aria-hidden="true">·</span>
          <ClockIcon size={12} aria-hidden="true" className="shrink-0" />
          <time
            className="shrink-0 tabular-nums"
            dateTime={item.until}
            title={t("snoozeReturns", { when })}
          >
            {when}
          </time>
        </span>
      </button>
      <SnoozeMenu
        groupId={groupId}
        target={target}
        until={item.until}
        // Wake now on its way decides the row first.
        disabled={!row.writable || busy}
        onChanged={onRefresh}
      />
      <button
        type="button"
        data-snooze-wake={item.id}
        aria-describedby={titleId}
        // Stays enabled while it is saved: a focused control that turns off drops focus.
        disabled={!row.writable}
        aria-busy={busy || undefined}
        className="min-h-10 shrink-0 text-xs text-[var(--color-text-secondary)] underline disabled:opacity-45"
        onClick={() => void wake()}
      >
        {t("snoozeWake")}
      </button>
    </div>
  );
}

/**
 * The Snoozed view of Waiting for you: each item with where it is from and when it comes back.
 * Opening one goes to its message or task; the clock moves it to another time; Wake now puts it
 * back in Now at once. Answers are given in Now or in the conversation, not here.
 */
export function SnoozedList({
  rows,
  onOpenMessage,
  onOpenTaskDetails,
  onRefresh,
}: {
  rows: readonly SnoozedRow[];
  onOpenMessage: (groupId: string, eventId: string) => void;
  onOpenTaskDetails: (groupId: string, taskId: string) => void;
  onRefresh: () => void;
}) {
  return (
    <ul className="flex flex-col gap-3" data-snoozed-list="">
      {rows.map((row) => (
        // A row that leaves hands focus to the next one, as the cards of Now do (PendingInbox).
        <li
          key={row.key}
          tabIndex={-1}
          data-pending-inbox-card={`snoozed:${row.key}`}
          className="outline-none"
        >
          <SnoozedRowView
            row={row}
            onOpenMessage={onOpenMessage}
            onOpenTaskDetails={onOpenTaskDetails}
            onRefresh={onRefresh}
          />
        </li>
      ))}
    </ul>
  );
}
