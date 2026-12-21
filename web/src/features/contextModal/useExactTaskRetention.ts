import { useCallback, useMemo, useRef, type Dispatch, type SetStateAction } from "react";
import type { Task } from "../../types";
import { removeTaskDetail, type TaskColumnPages } from "./taskBoardData";

// The editor can outlive the page that supplied its task, even before
// the first detail request resolves. Take the snapshot at reload time:
// changing the selection alone must not trigger a reload.
export function useExactTaskRetention(
  columns: TaskColumnPages,
  selectedTaskId: string | undefined,
  setColumns: Dispatch<SetStateAction<TaskColumnPages>>,
) {
  const selected = useRef<Task | undefined>(undefined);
  selected.current = useMemo(() => {
    if (!selectedTaskId) return undefined;
    for (const column of Object.values(columns)) {
      const task = column.items.find((item) => item.id === selectedTaskId);
      if (task) return task;
    }
    return undefined;
  }, [columns, selectedTaskId]);

  const onTaskMissing = useCallback(
    (id: string) => {
      // forgetTask and refresh can run before React renders the removal.
      if (selected.current?.id === id) selected.current = undefined;
      setColumns((current) => removeTaskDetail(current, id));
    },
    [setColumns],
  );
  return { selected, onTaskMissing };
}
