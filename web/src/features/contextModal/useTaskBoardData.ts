import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  fetchTaskPage,
  fetchTaskPages,
  type TaskAttentionFilter,
  type TaskPageFacets,
  type TaskPageStatus,
} from "../../services/api";
import type { Task } from "../../types";
import {
  applyTaskPage,
  createTaskColumnPages,
  EMPTY_TASK_FACETS,
  PRIMARY_TASK_PAGE_STATUSES,
  prepareTaskColumnsForReload,
  TASK_PAGE_SIZE,
  TASK_PAGE_STATUSES,
  shouldRefreshTaskRevision,
  taskPageError,
  type TaskColumnPages,
  type UseTaskBoardDataOptions,
} from "./taskBoardData";
import { deriveTaskBoardView } from "./taskBoardView";
import { useExactTaskRetention } from "./useExactTaskRetention";
import { useTaskDetailData } from "./useTaskDetailData";

function useDebouncedValue(value: string, delay: number): string {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(value), delay);
    return () => window.clearTimeout(timer);
  }, [delay, value]);
  return debounced;
}

export function useTaskBoardData(options: UseTaskBoardDataOptions) {
  const query = useDebouncedValue(options.query.trim(), 250);
  const [columns, setColumns] = useState<TaskColumnPages>(createTaskColumnPages);
  const [facets, setFacets] = useState<TaskPageFacets>(EMPTY_TASK_FACETS);
  const [taskIndex, setTaskIndex] = useState<Task[]>([]);
  const [tasksVersion, setTasksVersion] = useState("");
  const [error, setError] = useState("");
  // A selected task can be displayed outside the filter. Count page results only.
  const [matchResult, setMatchResult] = useState<{
    key: string;
    count: number;
    tasksVersion: string;
  } | null>(null);
  const tasksVersionRef = useRef("");
  const generationRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const currentGroup = useRef(options.groupId);
  currentGroup.current = options.isOpen ? options.groupId : "";
  const { selected, onTaskMissing } = useExactTaskRetention(
    columns,
    options.selectedTaskId,
    setColumns,
  );
  const getTasksVersion = useCallback(() => tasksVersionRef.current, []);
  const {
    detailTasks,
    deleteInfoById,
    loadTaskDetail,
    discardPendingRead,
    forgetTask,
    rememberTask,
  } = useTaskDetailData({
    groupId: options.groupId,
    isOpen: options.isOpen,
    onTaskMissing,
    getTasksVersion,
  });
  // The selection can change during a load, and can be outside all loaded pages.
  const selection = useRef<{ id: string; version?: string } | undefined>(undefined);
  const id = options.selectedTaskId?.trim();
  selection.current = id ? { id, version: deleteInfoById[id]?.tasksVersion } : undefined;
  const attention = options.filter === "all" ? undefined : options.filter;
  const assignee = options.assignee === "__all__" ? "" : options.assignee;
  const requestKey = JSON.stringify([
    options.groupId,
    query,
    options.assignee,
    options.filter,
    options.includeArchived,
  ]);
  const currentKey = JSON.stringify([
    options.groupId,
    options.query.trim(),
    options.assignee,
    options.filter,
    options.includeArchived,
  ]);

  const rememberVersion = useCallback((value: string) => {
    tasksVersionRef.current = value;
    setTasksVersion(value);
  }, []);

  useEffect(() => {
    abortRef.current?.abort();
    generationRef.current += 1;
    setColumns(createTaskColumnPages());
    selected.current = undefined;
    selection.current = undefined;
    tasksVersionRef.current = "";
    setFacets(EMPTY_TASK_FACETS);
    setTaskIndex([]);
    setTasksVersion("");
    setError("");
    setMatchResult(null);
  }, [options.groupId, selected]);

  const reload = useCallback(async () => {
    // A read-back retry from a previous group must not cancel this group's request.
    if (!options.isOpen || !options.groupId || currentGroup.current !== options.groupId) return;
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    const generation = ++generationRef.current;
    const statuses = options.includeArchived ? TASK_PAGE_STATUSES : PRIMARY_TASK_PAGE_STATUSES;
    setError("");
    if (selected.current) rememberTask(selected.current);
    setColumns((current) => prepareTaskColumnsForReload(current, statuses));
    const response = await fetchTaskPages(options.groupId, {
      statuses,
      limit: TASK_PAGE_SIZE,
      query,
      assignee,
      attention: attention as TaskAttentionFilter | undefined,
      includeIndex: true,
      signal: controller.signal,
    });
    if (controller.signal.aborted || generation !== generationRef.current) return;
    if (!response.ok) {
      setColumns((current) => {
        const next = { ...current };
        for (const status of statuses) next[status] = { ...next[status], loading: false };
        return next;
      });
      setError(taskPageError(response));
      return;
    }
    setColumns((current) => {
      let next = current;
      for (const status of statuses) {
        const page = response.result.pages[status];
        if (page) next = applyTaskPage(next, status, page, false);
      }
      return next;
    });
    setFacets(response.result.facets);
    setTaskIndex(response.result.taskIndex);
    const counts = statuses.map((status) => response.result.pages[status]);
    const count = counts.reduce((total, page) => total + (page?.totalCount ?? 0), 0);
    setMatchResult(
      counts.every((page) => page?.totalCountKnown) && Number.isSafeInteger(count)
        ? { key: requestKey, count, tasksVersion: response.result.tasksVersion }
        : null,
    );
    // A filter can see the next revision before the context does. A link can
    // also load a detail before the first page. Read against the accepted page.
    const open = selection.current;
    const previous = tasksVersionRef.current || open?.version || "";
    rememberVersion(response.result.tasksVersion);
    if (open && shouldRefreshTaskRevision(previous, response.result.tasksVersion)) {
      void loadTaskDetail(open.id);
    }
  }, [
    assignee,
    attention,
    loadTaskDetail,
    options.groupId,
    options.includeArchived,
    options.isOpen,
    query,
    requestKey,
    rememberVersion,
    rememberTask,
    selected,
  ]);

  useEffect(() => {
    void reload();
    return () => abortRef.current?.abort();
  }, [reload]);

  useEffect(() => {
    if (options.isOpen) return;
    generationRef.current += 1;
    selected.current = undefined;
    setColumns(createTaskColumnPages());
    setError("");
    setMatchResult(null);
  }, [options.isOpen, selected]);

  useEffect(() => {
    const externalVersion = String(options.contextTasksVersion || "").trim();
    if (
      !options.isOpen ||
      tasksVersionRef.current !== tasksVersion ||
      !shouldRefreshTaskRevision(tasksVersion, externalVersion)
    )
      return;
    void reload();
  }, [options.contextTasksVersion, options.isOpen, reload, tasksVersion]);

  const refresh = useCallback(
    (readBackId?: string) => {
      if (readBackId) discardPendingRead(readBackId);
      return reload();
    },
    [discardPendingRead, reload],
  );

  const loadMore = useCallback(
    async (status: TaskPageStatus) => {
      const current = columns[status];
      if (
        !options.groupId ||
        currentGroup.current !== options.groupId ||
        current.loading ||
        !current.hasMore
      )
        return;
      const generation = generationRef.current;
      setColumns((value) => ({ ...value, [status]: { ...value[status], loading: true } }));
      const response = await fetchTaskPage(options.groupId, {
        status,
        offset: current.nextOffset,
        limit: TASK_PAGE_SIZE,
        query,
        assignee,
        attention: attention as TaskAttentionFilter | undefined,
        signal: abortRef.current?.signal,
      });
      if (generation !== generationRef.current) return;
      if (!response.ok) {
        setColumns((value) => ({ ...value, [status]: { ...value[status], loading: false } }));
        setError(taskPageError(response));
        return;
      }
      if (tasksVersionRef.current && response.result.tasksVersion !== tasksVersionRef.current) {
        await reload();
        return;
      }
      setColumns((value) => applyTaskPage(value, status, response.result, true));
      setFacets(response.result.facets);
      rememberVersion(response.result.tasksVersion);
    },
    [assignee, attention, columns, options.groupId, query, reload, rememberVersion],
  );

  const view = useMemo(
    () => deriveTaskBoardView(columns, detailTasks, facets, options.selectedTaskId),
    [columns, detailTasks, facets, options.selectedTaskId],
  );
  return {
    columns,
    ...view,
    taskIndex,
    facets,
    error,
    matchingCount:
      options.isOpen &&
      !error &&
      matchResult?.key === currentKey &&
      !shouldRefreshTaskRevision(matchResult.tasksVersion, options.contextTasksVersion || "") &&
      !TASK_PAGE_STATUSES.some((status) => columns[status].loading)
        ? matchResult.count
        : null,
    deleteInfoById,
    // The search the board is requesting; it changes once typing pauses.
    searchQuery: query,
    loading: TASK_PAGE_STATUSES.some((status) => columns[status].loading),
    refresh,
    loadMore,
    loadTaskDetail,
    forgetTask,
  };
}
