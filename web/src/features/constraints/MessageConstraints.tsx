import { memo, useMemo } from "react";
import { useTranslation } from "react-i18next";

import { useGroupStore } from "../../stores/useGroupStore";
import { ConstraintLine } from "./ConstraintLine";
import { constraintsFromMessage, type ConstraintEntry } from "./entries";
import { constraintRows } from "./rows";
import { useConstraintStore, type RemovedConstraint } from "./useConstraintStore";

const NO_ENTRIES: ConstraintEntry[] = [];
const NONE_REMOVED: RemovedConstraint[] = [];

/** Under a message of the user's: what the lead recorded from it for the whole Group. */
export const MessageConstraints = memo(function MessageConstraints({
  groupId,
  eventId,
}: {
  groupId: string;
  eventId: string;
}) {
  const { t } = useTranslation("chat");
  const entries = useGroupStore((state) =>
    state.selectedGroupId === groupId
      ? constraintsFromMessage(state.groupContext, eventId)
      : NO_ENTRIES,
  );
  const withdrawn = useConstraintStore((state) =>
    state.groupId === groupId ? state.removed : NONE_REMOVED,
  );
  const rows = useMemo(
    () =>
      constraintRows(
        entries,
        withdrawn.filter((entry) => entry.sourceEventId === eventId),
      ),
    [entries, eventId, withdrawn],
  );
  if (!rows.length) return null;

  return (
    <div data-message-constraints>
      {rows.map((row) => (
        <ConstraintLine key={row.key} groupId={groupId} row={row}>
          {t("constraints.recorded", { text: row.entry.text })}
        </ConstraintLine>
      ))}
    </div>
  );
});
