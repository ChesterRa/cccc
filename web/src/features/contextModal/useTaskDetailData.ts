import { useCallback, useEffect, useRef, useState } from "react";
import { fetchTaskById } from "../../services/api";
import type { Task } from "../../types";
import type { TaskDeleteInfoById } from "./taskBoardData";

export function useTaskDetailData({
  groupId,
  isOpen,
  onTaskMissing,
  getTasksVersion = () => "",
}: {
  groupId: string;
  isOpen: boolean;
  onTaskMissing: (taskId: string) => void;
  getTasksVersion?: () => string;
}) {
  const [detailTasks, setDetailTasks] = useState<Record<string, Task>>({});
  const [deleteInfoById, setDeleteInfoById] = useState<TaskDeleteInfoById>({});
  const groupIdRef = useRef(groupId);
  groupIdRef.current = groupId;
  const getTasksVersionRef = useRef(getTasksVersion);
  getTasksVersionRef.current = getTasksVersion;
  const requests = useRef(new Map<string, Promise<Task | null>>());
  const rememberTask = useCallback((task: Task) => {
    setDetailTasks((current) => {
      const cached = current[task.id];
      // A dependency can finish without changing this task's revision.
      if (cached && (cached.rev ?? 0) > (task.rev ?? 0)) return current;
      return { ...current, [task.id]: task };
    });
  }, []);

  const removeCurrentTask = useCallback(
    (taskId: string) => {
      setDetailTasks((current) => omit(current, taskId));
      setDeleteInfoById((current) => omit(current, taskId));
      onTaskMissing(taskId);
    },
    [onTaskMissing],
  );

  useEffect(() => {
    if (isOpen) return;
    setDetailTasks({});
    setDeleteInfoById({});
  }, [isOpen]);

  useEffect(() => {
    requests.current.clear();
    setDetailTasks({});
    setDeleteInfoById({});
  }, [groupId]);

  const loadTaskDetail = useCallback(
    (taskId: string): Promise<Task | null> => {
      const id = taskId.trim();
      if (!id || !groupId) return Promise.resolve(null);
      const requestVersion = getTasksVersionRef.current();
      const requestKey = taskRequestKey(groupId, id, requestVersion);
      const pending = requests.current.get(requestKey);
      if (pending) return pending;
      const requestGroupId = groupId;
      const request: Promise<Task | null> = fetchTaskById(groupId, id)
        .then((response) => {
          if (requests.current.get(requestKey) !== request) return null;
          if (requestGroupId !== groupIdRef.current) return null;
          if (requestVersion !== getTasksVersionRef.current()) return null;
          if (!response.ok) {
            if (response.error?.code === "task_not_found") removeCurrentTask(id);
            return null;
          }
          if (requestVersion && response.result.tasksVersion !== requestVersion) return null;
          setDetailTasks((current) => ({ ...current, [id]: response.result.task }));
          setDeleteInfoById((current) => ({
            ...current,
            [id]: {
              ...response.result.deleteInfo,
              tasksVersion: response.result.tasksVersion,
              rev: response.result.task.rev,
            },
          }));
          return response.result.task;
        })
        .finally(() => {
          if (requests.current.get(requestKey) === request) requests.current.delete(requestKey);
        });
      requests.current.set(requestKey, request);
      return request;
    },
    [groupId, removeCurrentTask],
  );

  // A read started before a write cannot confirm that write or undo a removal.
  const discardPendingRead = useCallback(
    (taskId: string) => {
      requests.current.delete(taskRequestKey(groupId, taskId, getTasksVersionRef.current()));
    },
    [groupId],
  );

  const forgetTask = useCallback(
    (taskId: string) => {
      discardPendingRead(taskId);
      removeCurrentTask(taskId);
    },
    [discardPendingRead, removeCurrentTask],
  );
  return {
    detailTasks,
    deleteInfoById,
    loadTaskDetail,
    discardPendingRead,
    forgetTask,
    rememberTask,
  };
}

function taskRequestKey(groupId: string, taskId: string, tasksVersion: string): string {
  return `${groupId}\u0000${taskId}\u0000${tasksVersion}`;
}

function omit<T>(record: Record<string, T>, key: string): Record<string, T> {
  const next = { ...record };
  delete next[key];
  return next;
}
