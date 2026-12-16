import type { Task, TaskMessageRef } from "../types";

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function trimString(value: unknown): string {
  return typeof value === "string" ? value.trim() : value == null ? "" : String(value).trim();
}

export function isTaskMessageRef(value: unknown): value is TaskMessageRef {
  const record = asRecord(value);
  if (!record) return false;
  return trimString(record.kind) === "task_ref" && !!trimString(record.task_id);
}

export function getTaskMessageRefs(value: unknown): TaskMessageRef[] {
  if (!Array.isArray(value)) return [];
  return value.filter(isTaskMessageRef);
}

export type TaskRefStateKey =
  | "planned"
  | "active"
  | "handoff"
  | "waiting_user"
  | "blocked"
  | "done"
  | "archived"
  | "linked";

export function getTaskRefStateKey(ref: TaskMessageRef, task?: Task | null): TaskRefStateKey {
  // A cleared handoff or wait must not reappear from the message snapshot.
  const current = task ?? ref;
  const status = trimString(current.status).toLowerCase();
  const waitingOn = trimString(current.waiting_on).toLowerCase();
  const blockedBy = task?.open_blocked_by ?? task?.blocked_by;

  if (status === "done") return "done";
  if (status === "archived") return "archived";
  if (trimString(current.handoff_to)) return "handoff";
  if (waitingOn === "user") return "waiting_user";
  if (
    waitingOn === "actor" ||
    waitingOn === "external" ||
    blockedBy?.some((id) => trimString(id))
  ) {
    return "blocked";
  }
  if (status === "active") return "active";
  if (status === "planned") return "planned";
  return "linked";
}

export function getTaskRefChipLabel(ref: TaskMessageRef, task?: Task | null): string {
  const taskId = trimString(task?.id || ref.task_id);
  const title = trimString(task?.title || ref.title);
  if (taskId && title) return `${taskId} · ${title}`;
  return taskId || title || "Task";
}
