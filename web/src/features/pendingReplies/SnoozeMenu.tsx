import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ClockIcon } from "../../components/Icons";
import { Button } from "../../components/ui/button";
import { IconButton } from "../../components/ui/icon-button";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import type { SnoozeDuration, SnoozeTarget } from "../../services/api/pendingReplies";
import { useUIStore } from "../../stores/useUIStore";
import { classNames } from "../../utils/classNames";
import { SNOOZE_DURATIONS, snoozeDurationLabel, snoozeTimeText, writeSnooze } from "./snooze";

/**
 * The clock on a request or a task waiting for the user: it puts the item off for one of five
 * spans, each shown with the time it comes back, or moves a snoozed one to another time. The
 * same control and look on every row that can be snoozed.
 */
export function SnoozeMenu({
  groupId,
  target,
  until,
  disabled,
  onChanged,
  className,
}: {
  groupId: string;
  target: SnoozeTarget;
  /** When the item comes back, if it is snoozed now; sent back so a newer choice is kept. */
  until: string | null;
  /** A reply or a mark is on its way, or the snooze state cannot be read. */
  disabled?: boolean;
  /** The list should be read again. */
  onChanged: () => void;
  className?: string;
}) {
  const { t, i18n } = useTranslation("layout");
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  // What the menu was opened on: its times, and the time and version the choice replaces. A
  // change from elsewhere meanwhile is then refused by the daemon instead of overwritten here.
  const [opened, setOpened] = useState(() => ({ at: new Date(), until, target }));
  // When an answer or a mark starts while a choice is saved, this menu says nothing of its
  // outcome: the answer or mark may end the wait, and the list read again shows what holds.
  const saving = useRef(false);
  const overtaken = useRef(false);
  useEffect(() => {
    if (!disabled) return;
    setOpen(false);
    if (saving.current) overtaken.current = true;
  }, [disabled]);
  const language = i18n.resolvedLanguage || i18n.language || "en";
  const label = t("snooze");

  const choose = async (duration: SnoozeDuration) => {
    setOpen(false);
    if (saving.current || disabled) return;
    saving.current = true;
    overtaken.current = false;
    setBusy(true);
    const { result, until: saved } = await writeSnooze(
      groupId,
      opened.target,
      duration,
      opened.until,
      onChanged,
    );
    saving.current = false;
    setBusy(false);
    if (overtaken.current) return;
    const notice = (message: string) => useUIStore.getState().showNotice({ message });
    if (result === "done" && saved)
      notice(t("snoozeDone", { when: snoozeTimeText(new Date(saved), new Date(), language, t) }));
    else notice(t(result === "changed" ? "snoozeChanged" : "snoozeFailed"));
  };

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        // While a choice is saved the menu stays shut; the clock keeps focus, so a keyboard
        // user stays in place if the row does not leave.
        if (next && busy) return;
        if (next) setOpened({ at: new Date(), until, target });
        setOpen(next);
      }}
    >
      <PopoverTrigger asChild>
        <IconButton
          label={label}
          variant="ghost"
          size="sm"
          disabled={disabled}
          aria-busy={busy || undefined}
          data-snooze-trigger=""
          className={classNames(
            "shrink-0 text-[var(--color-text-secondary)] pointer-coarse:size-10",
            className,
          )}
        >
          <ClockIcon size={16} aria-hidden="true" />
        </IconButton>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        collisionPadding={12}
        data-lcd-menu
        data-snooze-menu=""
        className="w-[min(18rem,var(--radix-popover-content-available-width))] p-1"
      >
        <div role="group" aria-label={t("snoozeMenu")} className="flex flex-col">
          <div
            className="px-3 pt-1 text-[length:max(0.6875rem,9px)] leading-4 text-[var(--color-text-muted)]"
            aria-hidden="true"
          >
            {t("snoozeMenu")}
          </div>
          {SNOOZE_DURATIONS.map((duration) => {
            const name = snoozeDurationLabel(duration, t);
            const back = snoozeTimeText(
              new Date(opened.at.getTime() + duration * 1000),
              opened.at,
              language,
              t,
            );
            return (
              <Button
                key={duration}
                variant="ghost"
                size="sm"
                className="justify-between gap-4 rounded-lg px-3"
                data-snooze-duration={duration}
                aria-label={`${name}, ${back}`}
                onClick={() => void choose(duration)}
              >
                <span>{name}</span>
                <span className="text-[var(--color-text-secondary)] tabular-nums">{back}</span>
              </Button>
            );
          })}
        </div>
        <p className="mt-1 border-t border-[var(--glass-border-subtle)] px-3 pb-1 pt-2 text-xs text-[var(--color-text-tertiary)]">
          {t("snoozeNote")}
        </p>
      </PopoverContent>
    </Popover>
  );
}
