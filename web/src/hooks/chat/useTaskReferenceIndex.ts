import { useEffect, useMemo, useRef, useState } from "react";
import { fetchTasksByIds } from "../../services/api";
import type { LedgerEvent, Task } from "../../types";
import { isInboundCopy } from "../../utils/inboundCopy";
import { extractMessageTaskCandidateIds } from "../../utils/mentionHighlight";
import { getTaskMessageRefs } from "../../utils/taskRefs";
import { useCachedGroupTaskIndex, type GroupTaskIndexEntry } from "./useGroupTaskIndex";

const TASK_ID_BATCH_SIZE = 100;
const TASK_FETCH_RETRY_DELAY_MS = 1_000;
const EMPTY_TASK_MAP = new Map<string, Task>();

export function collectTaskReferenceIds(
  events: readonly LedgerEvent[],
  options?: {
    includeBodyText?: boolean;
    indexedIds?: ReadonlyMap<string, GroupTaskIndexEntry> | ReadonlySet<string>;
  },
): string[] {
  const ids = new Set<string>();
  const includeBodyText = Boolean(options?.includeBodyText);
  const indexedIds = options?.indexedIds;
  for (const event of events) {
    if (isInboundCopy(event)) continue;
    const data = event.data as { refs?: unknown; text?: unknown } | undefined;
    const refs = getTaskMessageRefs(data?.refs);
    for (const ref of refs) {
      const id = String(ref.task_id || "").trim();
      if (id) ids.add(id);
    }
    if (includeBodyText && (!event.kind || event.kind === "chat.message")) {
      const text = typeof data?.text === "string" ? data.text : "";
      if (text) {
        for (const id of extractMessageTaskCandidateIds(text)) {
          if (indexedIds?.has(id)) continue;
          ids.add(id);
        }
      }
    }
  }
  return Array.from(ids).sort();
}

function taskMap(tasks: readonly Task[]): Map<string, Task> {
  const result = new Map<string, Task>();
  for (const task of tasks) {
    const id = String(task.id || "").trim();
    if (id) result.set(id, task);
  }
  return result;
}

export function useTaskReferenceIndex({
  groupId,
  events,
  tasksVersion,
  seedTasks,
  groupTaskIndex,
}: {
  groupId: string;
  events: readonly LedgerEvent[];
  tasksVersion?: string;
  seedTasks?: readonly Task[];
  groupTaskIndex?: { ready: boolean; byId: ReadonlyMap<string, GroupTaskIndexEntry> };
}): Map<string, Task> {
  const cachedGroupIndex = useCachedGroupTaskIndex(groupId);
  const effectiveIndex = groupTaskIndex ?? cachedGroupIndex;
  const indexReady = Boolean(effectiveIndex?.ready);
  const indexedById = effectiveIndex?.byId;
  const ids = useMemo(
    () =>
      collectTaskReferenceIds(events, {
        includeBodyText: indexReady,
        indexedIds: indexReady ? indexedById : undefined,
      }),
    [events, indexReady, indexedById],
  );
  const idsKey = ids.join("\u0000");
  const [state, setState] = useState<{ groupId: string; byId: Map<string, Task> }>(() => ({
    groupId,
    byId: taskMap(seedTasks || []),
  }));
  const [retryKey, setRetryKey] = useState(0);
  const byIdRef = useRef(state.byId);
  const groupIdRef = useRef(groupId);
  const fetchedVersionRef = useRef("");
  // Confirmed-absent IDs for the active (groupId, tasksVersion); failed requests never mark absent.
  const absentRef = useRef<{ groupId: string; version: string; ids: Set<string> }>({
    groupId,
    version: "",
    ids: new Set(),
  });
  byIdRef.current = state.groupId === groupId ? state.byId : EMPTY_TASK_MAP;
  groupIdRef.current = groupId;

  useEffect(() => {
    const seeded = taskMap(seedTasks || []);
    byIdRef.current = seeded;
    fetchedVersionRef.current = "";
    absentRef.current = { groupId, version: "", ids: new Set() };
    setState({ groupId, byId: seeded });
  }, [groupId, seedTasks]);

  useEffect(() => {
    const stableIds = idsKey ? idsKey.split("\u0000") : [];
    if (!groupId || stableIds.length === 0) return;
    const version = String(tasksVersion || "").trim();
    const refreshAll = Boolean(version && version !== fetchedVersionRef.current);
    if (absentRef.current.groupId !== groupId || absentRef.current.version !== version) {
      absentRef.current = { groupId, version, ids: new Set() };
    }
    const wanted = refreshAll
      ? stableIds
      : stableIds.filter((id) => !byIdRef.current.has(id) && !absentRef.current.ids.has(id));
    if (wanted.length === 0) {
      if (version) fetchedVersionRef.current = version;
      return;
    }
    const controller = new AbortController();
    let retryTimer: number | undefined;
    const scheduleRetry = () => {
      if (controller.signal.aborted || retryTimer !== undefined) return;
      retryTimer = window.setTimeout(
        () => setRetryKey((value) => value + 1),
        TASK_FETCH_RETRY_DELAY_MS,
      );
    };
    const batches = Array.from(
      { length: Math.ceil(wanted.length / TASK_ID_BATCH_SIZE) },
      (_, index) => wanted.slice(index * TASK_ID_BATCH_SIZE, (index + 1) * TASK_ID_BATCH_SIZE),
    );
    void Promise.all(
      batches.map((batch) => fetchTasksByIds(groupId, batch, controller.signal)),
    ).then((responses) => {
      if (controller.signal.aborted || groupIdRef.current !== groupId) return;
      const complete = responses.every((response) => response.ok);
      const next = new Map(byIdRef.current);
      if (refreshAll && complete) {
        next.clear();
        absentRef.current = { groupId, version, ids: new Set() };
      }
      let mapChanged = refreshAll && complete && byIdRef.current.size > 0;
      for (let i = 0; i < responses.length; i += 1) {
        const response = responses[i];
        const batch = batches[i];
        if (!response.ok) continue;
        const foundInBatch = new Set<string>();
        for (const task of response.result.tasks) {
          foundInBatch.add(task.id);
          absentRef.current.ids.delete(task.id);
          next.set(task.id, task);
          mapChanged = true;
        }
        // Only successful responses confirm an ID is absent for this (groupId, version).
        for (const id of batch) {
          if (!foundInBatch.has(id)) {
            absentRef.current.ids.add(id);
          }
        }
      }
      if (mapChanged) {
        byIdRef.current = next;
        setState({ groupId, byId: next });
      }
      if (complete && version) {
        fetchedVersionRef.current = version;
      }
      if (!complete) scheduleRetry();
    }, scheduleRetry);
    return () => {
      controller.abort();
      if (retryTimer !== undefined) window.clearTimeout(retryTimer);
    };
  }, [groupId, idsKey, retryKey, tasksVersion]);

  // Never expose the previous group's Map on the first render frame after a group switch.
  if (state.groupId !== groupId) {
    return seedTasks?.length ? taskMap(seedTasks) : EMPTY_TASK_MAP;
  }
  return state.byId;
}
