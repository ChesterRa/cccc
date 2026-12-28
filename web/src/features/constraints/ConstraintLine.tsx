import { useId, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { formatCalendarDay } from "../../utils/time";
import type { ConstraintRow } from "./rows";
import { useConstraintStore } from "./useConstraintStore";

/**
 * One constraint with its way out, and, once withdrawn, the way back in the same place. The
 * key stays one element through both and is never disabled, which would drop the keyboard
 * focus; the store ignores a press while the last one is under way.
 */
export function ConstraintLine({
  groupId,
  row: { entry, removed },
  readOnly = false,
  children,
}: {
  groupId: string;
  row: ConstraintRow;
  /** Someone who may only look sees the words, not the way out. */
  readOnly?: boolean;
  /** What the line says while the constraint is in force. */
  children: ReactNode;
}) {
  const { t, i18n } = useTranslation("chat");
  const textId = useId();
  const mine = useConstraintStore((state) => state.groupId === groupId);
  const busy = useConstraintStore((state) => mine && !!state.busy[entry.id]);
  const problem = useConstraintStore((state) => (mine ? state.problems[entry.id] : undefined));
  const drop = useConstraintStore((state) => state.drop);
  const undo = useConstraintStore((state) => state.undo);

  return (
    <div data-constraint-line data-constraint-removed={removed || undefined}>
      <span id={textId} data-constraint-text aria-live="polite">
        {removed ? t("constraints.removed", { text: entry.text }) : children}
      </span>
      {!removed && entry.replacesDate !== undefined ? (
        <span data-constraint-replaces>
          {entry.replacesDate
            ? t("constraints.replaces", {
                date: formatCalendarDay(entry.replacesDate, i18n?.language),
              })
            : t("constraints.replacesEarlier")}
        </span>
      ) : null}
      {entry.id && !readOnly ? (
        <button
          type="button"
          data-constraint-key
          aria-disabled={busy || undefined}
          aria-describedby={textId}
          onClick={async (event) => {
            const key = event.currentTarget;
            await (removed ? undo(groupId, entry) : drop(groupId, entry));
            // One that is put back stands last, and moving its line there takes the focus away.
            if (key.isConnected && document.activeElement === document.body)
              key.focus({ preventScroll: true });
          }}
        >
          {removed ? t("constraints.undo") : t("constraints.drop")}
        </button>
      ) : null}
      {problem ? (
        <span data-constraint-problem role="alert">
          {problem.kind === "failed"
            ? t(removed ? "constraints.undoFailed" : "constraints.dropFailed", {
                reason: problem.message,
              })
            : t(
                problem.kind === "changed" ? "constraints.changedMeanwhile" : "constraints.unknown",
              )}
        </span>
      ) : null}
    </div>
  );
}
