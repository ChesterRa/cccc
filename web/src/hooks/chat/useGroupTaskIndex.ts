import { useEffect } from "react";
import { create } from "zustand";
import { onAuthChange } from "../../services/api/base";
import { fetchTaskPages } from "../../services/api/tasks";
import { useGroupStore } from "../../stores";

export interface GroupTaskIndexEntry {
  id: string;
  title: string;
  status: string;
}

export interface GroupTaskIndexResult {
  ready: boolean;
  entries: GroupTaskIndexEntry[];
  byId: Map<string, GroupTaskIndexEntry>;
}

const EMPTY_ENTRIES: GroupTaskIndexEntry[] = [];
const EMPTY_BY_ID = new Map<string, GroupTaskIndexEntry>();
const EMPTY_RESULT: GroupTaskIndexResult = {
  ready: false,
  entries: EMPTY_ENTRIES,
  byId: EMPTY_BY_ID,
};

interface CachedGroupTaskIndex extends GroupTaskIndexResult {
  groupId: string;
  fetchedVersion: string;
}

interface GroupTaskIndexStoreState {
  byGroup: Record<string, CachedGroupTaskIndex>;
  authEpoch: number;
  setGroupIndex: (snapshot: CachedGroupTaskIndex) => void;
  reset: () => void;
}

const useGroupTaskIndexStore = create<GroupTaskIndexStoreState>((set) => ({
  byGroup: {},
  authEpoch: 0,
  setGroupIndex: (snapshot) =>
    set((state) => ({ byGroup: { ...state.byGroup, [snapshot.groupId]: snapshot } })),
  reset: () => set((state) => ({ byGroup: {}, authEpoch: state.authEpoch + 1 })),
}));

interface InFlightRequest {
  version: string;
  controller: AbortController;
}

const inFlightByGroup = new Map<string, InFlightRequest>();

function normalizeIndexEntries(
  tasks: readonly { id?: unknown; title?: unknown; status?: unknown }[],
): { entries: GroupTaskIndexEntry[]; byId: Map<string, GroupTaskIndexEntry> } {
  const entries: GroupTaskIndexEntry[] = [];
  const byId = new Map<string, GroupTaskIndexEntry>();
  for (const task of tasks) {
    const id = String(task.id || "")
      .trim()
      .toUpperCase();
    if (!id || byId.has(id)) continue;
    const entry: GroupTaskIndexEntry = {
      id,
      title: String(task.title || "").trim(),
      status: String(task.status || "")
        .trim()
        .toLowerCase(),
    };
    entries.push(entry);
    byId.set(id, entry);
  }
  return { entries, byId };
}

function getCurrentGroupTasksVersion(groupId: string): string {
  const state = useGroupStore.getState();
  if (state.selectedGroupId !== groupId) return "";
  return String(state.groupContext?.tasks_version || "").trim();
}

export function ensureGroupTaskIndex(groupId: string, tasksVersion: string): void {
  const gid = String(groupId || "").trim();
  if (!gid) return;
  const targetVersion = String(tasksVersion || "").trim();
  const cached = useGroupTaskIndexStore.getState().byGroup[gid];
  if (cached?.ready && (!targetVersion || cached.fetchedVersion === targetVersion)) {
    return;
  }
  const active = inFlightByGroup.get(gid);
  if (active && (!targetVersion || active.version === targetVersion)) {
    return;
  }
  active?.controller.abort();
  const request = { version: targetVersion, controller: new AbortController() };
  inFlightByGroup.set(gid, request);
  // Compare the request itself so a response before a version or credential
  // change cannot publish data or remove the new request.
  const finish = () => {
    if (inFlightByGroup.get(gid) !== request) return false;
    inFlightByGroup.delete(gid);
    return true;
  };

  void fetchTaskPages(gid, {
    statuses: ["active"],
    limit: 1,
    includeIndex: true,
    signal: request.controller.signal,
  }).then(
    (response) => {
      if (!finish() || !response.ok) return;
      const liveVersion = getCurrentGroupTasksVersion(gid);
      const expectedVersion = liveVersion || targetVersion;
      const responseVersion = String(response.result.tasksVersion || "").trim();
      if (expectedVersion && responseVersion !== expectedVersion) {
        return;
      }
      const { entries, byId } = normalizeIndexEntries(response.result.taskIndex || []);
      useGroupTaskIndexStore
        .getState()
        .setGroupIndex({
          groupId: gid,
          fetchedVersion: responseVersion,
          ready: true,
          entries,
          byId,
        });
    },
    () => {
      finish();
    },
  );
}

/** Imperative lookup for hover tooltips without subscribing the bubble to title changes. */
export function getGroupTaskIndexEntry(
  groupId: string,
  taskId: string,
): GroupTaskIndexEntry | null {
  const gid = String(groupId || "").trim();
  const id = String(taskId || "")
    .trim()
    .toUpperCase();
  if (!gid || !id) return null;
  const cached = useGroupTaskIndexStore.getState().byGroup[gid];
  if (!cached || cached.groupId !== gid) return null;
  return cached.byId.get(id) ?? null;
}

/**
 * Narrow subscription for one message bubble's raw candidate IDs.
 * The returned key changes only when one of those IDs appears/disappears or enters/leaves
 * done/archived, keeping taskTokens stable so Markdown and Mermaid diagrams do not recompute
 * on title edits or active/planned changes.
 */
export function useGroupTaskCandidateKey(groupId: string, candidateIds: readonly string[]): string {
  const gid = String(groupId || "").trim();
  const enabled = Boolean(gid && candidateIds.length > 0);
  const tasksVersion = useGroupStore((state) =>
    state.selectedGroupId === gid ? String(state.groupContext?.tasks_version || "").trim() : "",
  );
  const authEpoch = useGroupTaskIndexStore((state) => state.authEpoch);

  useEffect(() => {
    if (!enabled) return;
    ensureGroupTaskIndex(gid, tasksVersion);
  }, [authEpoch, enabled, gid, tasksVersion]);

  return useGroupTaskIndexStore((state) => {
    if (!enabled) return "";
    const cached = state.byGroup[gid];
    if (!cached || cached.groupId !== gid || !cached.ready) return "";
    let key = "";
    for (const id of candidateIds) {
      const entry = cached.byId.get(id);
      if (!entry) continue;
      const muted = entry.status === "done" || entry.status === "archived" ? "1" : "0";
      key += key ? `,${id}:${muted}` : `${id}:${muted}`;
    }
    return key;
  });
}

/** Read the currently cached group task index (if ready) without triggering a fetch. */
export function useCachedGroupTaskIndex(groupId: string): GroupTaskIndexResult {
  const gid = String(groupId || "").trim();
  const cached = useGroupTaskIndexStore((state) => (gid ? state.byGroup[gid] : undefined));
  if (!gid || !cached || cached.groupId !== gid) {
    return EMPTY_RESULT;
  }
  return cached;
}

export function useGroupTaskIndex(groupId: string, enabled: boolean): GroupTaskIndexResult {
  const gid = String(groupId || "").trim();
  const tasksVersion = useGroupStore((state) =>
    state.selectedGroupId === gid ? String(state.groupContext?.tasks_version || "").trim() : "",
  );
  const authEpoch = useGroupTaskIndexStore((state) => state.authEpoch);

  useEffect(() => {
    if (!enabled || !gid) return;
    ensureGroupTaskIndex(gid, tasksVersion);
  }, [authEpoch, enabled, gid, tasksVersion]);

  const cached = useGroupTaskIndexStore((state) => (gid ? state.byGroup[gid] : undefined));
  if (!gid || !cached || cached.groupId !== gid) {
    return EMPTY_RESULT;
  }
  return cached;
}

function clearGroupTaskIndex(): void {
  for (const request of inFlightByGroup.values()) {
    request.controller.abort();
  }
  inFlightByGroup.clear();
  useGroupTaskIndexStore.getState().reset();
}

onAuthChange(clearGroupTaskIndex);

export { clearGroupTaskIndex as resetGroupTaskIndexStoreForTests };
