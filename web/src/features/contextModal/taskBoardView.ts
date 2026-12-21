import type { GroupTasksSummary, Task } from "../../types";
import type { BoardColumns } from "../../components/ContextModal/model";
import type { TaskPageFacets } from "../../services/api";
import { TASK_PAGE_STATUSES, type TaskColumnPages } from "./taskBoardData";

export function deriveTaskBoardView(
  columns: TaskColumnPages,
  detailTasks: Record<string, Task>,
  facets: TaskPageFacets,
  selectedTaskId?: string,
): {
  board: BoardColumns;
  tasks: Task[];
  taskMap: Map<string, Task>;
  tasksSummary: GroupTasksSummary;
} {
  const board = {
    planned: columns.planned.items,
    active: columns.active.items,
    done: columns.done.items,
    archived: columns.archived.items,
  };
  // Only server pages determine membership and order. A link or an editor
  // can keep one extra task visible without occupying a slot in the page.
  const taskMap = new Map(Object.values(detailTasks).map((task) => [task.id, task]));
  for (const column of Object.values(board)) {
    for (const task of column) taskMap.set(task.id, task);
  }
  const selected = selectedTaskId && taskMap.get(selectedTaskId);
  if (selected) {
    const status = TASK_PAGE_STATUSES.find((key) => key === selected.status);
    if (status && !board[status].some((task) => task.id === selected.id)) {
      board[status] = [...board[status], selected];
    }
  }
  const tasks = Array.from(taskMap.values());
  const statusCounts = facets.statusCounts;
  const liveTotal = Object.entries(statusCounts).reduce(
    (total, [status, count]) => total + (status === "archived" ? 0 : count),
    0,
  );
  return {
    board,
    tasks,
    taskMap,
    tasksSummary: {
      total: liveTotal,
      planned: statusCounts.planned || 0,
      active: statusCounts.active || 0,
      done: statusCounts.done || 0,
      archived: statusCounts.archived || 0,
    },
  };
}
