import { useTranslation } from "react-i18next";

import { formatCalendarDay } from "../../utils/time";
import { ConstraintLine } from "./ConstraintLine";
import type { ConstraintRow } from "./rows";

/** The Group's constraints, each with the day it dates from and its own way out. */
export function ConstraintList({
  groupId,
  rows,
  readOnly,
  onOpenMessage,
}: {
  groupId: string;
  rows: ConstraintRow[];
  readOnly: boolean;
  onOpenMessage?: (eventId: string) => void;
}) {
  const { t, i18n } = useTranslation("chat");
  return rows.map((row) => {
    const { text, date, sourceEventId } = row.entry;
    const day = formatCalendarDay(date, i18n?.language);
    return (
      <div key={row.key} data-goal-constraint>
        <ConstraintLine groupId={groupId} row={row} readOnly={readOnly}>
          {text}
          {day ? (
            sourceEventId && onOpenMessage && !readOnly ? (
              <button
                type="button"
                data-constraint-day
                title={t("constraints.from", { date: day })}
                onClick={() => onOpenMessage(sourceEventId)}
              >
                {day}
              </button>
            ) : (
              <span data-constraint-day>{day}</span>
            )
          ) : null}
        </ConstraintLine>
      </div>
    );
  });
}
