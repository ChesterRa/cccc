import { useUIStore } from "./useUIStore";
import type { Actor, GroupContext, GroupDoc, LedgerEvent } from "../types";
import * as api from "../services/api";
import { mergeLedgerEvents, projectCrossGroupReceipts } from "../utils/mergeLedgerEvents";
import {
  beginContextRequest,
  beginGroupRequestEpoch,
  buildChatBucketPatch,
  buildShellGroupDoc,
  buildPrimedGroupState,
  CACHED_TAIL_REFRESH_DELAY_MS,
  EMPTY_CHAT_BUCKET,
  ensureGroupChatBucket,
  filterUiEvents,
  getCachedGroupView,
  getGroupChatBucket,
  groupViewCache,
  type GroupChatBucket,
  type GroupViewSnapshot,
  INITIAL_LEDGER_TAIL_LIMIT,
  internalActorsRequestEpochByGroup,
  isLatestContextRequest,
  isLatestGroupRequestEpoch,
  loadGroupInFlight,
  loadGroupToken,
  loadSelectedGroupId,
  mergeActorUnreadCounts,
  reuseEqualActors,
  patchGroupRuntimeStatus,
  presentationRequestEpochByGroup,
  refreshActorsInFlight,
  refreshActorsQueued,
  refreshGroupsInFlight,
  refreshGroupsQueued,
  saveGroupView,
  saveSelectedGroupId,
  scheduleDeferredUnreadRefresh,
  setRefreshGroupsInFlight,
  setRefreshGroupsQueued,
  shouldDeferInitialTailRefresh,
  settingsRequestEpochByGroup,
  warmGroupInFlight,
  incrementLoadGroupToken,
  chatWindowRequestEpochByGroup,
  deriveRuntimeStatusFromActors,
} from "./groupStoreCore";
import type {
  GroupStoreAsyncActions,
  GroupStoreGet,
  GroupStoreSet,
  GroupState,
} from "./groupStoreTypes";
import { useComposerStore } from "./useComposerStore";
import { mergeOlderLedgerEvents } from "./groupHistoryMerge";
import { getGroupWarmupRead, startGroupWarmupRead } from "./groupWarmupRead";
import { recordMessageJumpFailure } from "../features/pushNotifications/messageJumpTrace";

function splitFetchedActors(actors: Actor[]): { actors: Actor[]; internalRuntimeActors: Actor[] } {
  const visibleActors: Actor[] = [];
  const internalRuntimeActors: Actor[] = [];
  for (const actor of Array.isArray(actors) ? actors : []) {
    const internalKind = String(actor.internal_kind || "")
      .trim()
      .toLowerCase();
    if (internalKind) {
      if (internalKind === "voice_secretary") {
        internalRuntimeActors.push(actor);
      }
      continue;
    }
    visibleActors.push(actor);
  }
  return { actors: visibleActors, internalRuntimeActors };
}

const loadGroupAbortControllers = new Map<string, AbortController>();

function abortStaleLoadGroupRequests(activeGroupId: string): void {
  const active = String(activeGroupId || "").trim();
  for (const [groupId, controller] of loadGroupAbortControllers.entries()) {
    if (groupId === active) continue;
    controller.abort();
    loadGroupAbortControllers.delete(groupId);
    loadGroupInFlight.delete(groupId);
  }
}

function abortedResponse<T>(): api.ApiResponse<T> {
  return { ok: false, error: { code: "aborted", message: "Request aborted" } };
}

function delayCachedTailRefresh<T>(
  task: () => Promise<api.ApiResponse<T>>,
  signal: AbortSignal,
): Promise<api.ApiResponse<T>> {
  if (signal.aborted) return Promise.resolve(abortedResponse<T>());
  return new Promise((resolve) => {
    const timeout = window.setTimeout(() => {
      signal.removeEventListener("abort", onAbort);
      if (signal.aborted) {
        resolve(abortedResponse<T>());
        return;
      }
      void task().then(resolve);
    }, CACHED_TAIL_REFRESH_DELAY_MS);
    const onAbort = () => {
      window.clearTimeout(timeout);
      resolve(abortedResponse<T>());
    };
    signal.addEventListener("abort", onAbort, { once: true });
  });
}

function projectFetchedChatEvents(events: LedgerEvent[]): LedgerEvent[] {
  return projectCrossGroupReceipts(filterUiEvents(events || [])).filter(
    (event) => event && event.kind === "chat.message",
  );
}

export function createGroupStoreAsyncActions(
  set: GroupStoreSet,
  get: GroupStoreGet,
): GroupStoreAsyncActions {
  // The actors a Group shows now: the selected Group's from the store, another's from its cache.
  const shownActors = (gid: string): Actor[] =>
    get().selectedGroupId === gid ? get().actors : getCachedGroupView(gid)?.actors || [];

  return {
    refreshGroups: async () => {
      if (refreshGroupsInFlight) {
        setRefreshGroupsQueued(true);
        return;
      }
      setRefreshGroupsInFlight(true);
      const selectedAtRequestStart = String(get().selectedGroupId || "").trim();
      try {
        const resp = await api.fetchGroups();
        if (resp.ok) {
          const next = resp.result.groups || [];
          const selectedBeforeApply = String(get().selectedGroupId || "").trim();
          const selectedChangedDuringRequest = selectedBeforeApply !== selectedAtRequestStart;
          const selectedExistsInNext =
            !!selectedBeforeApply &&
            next.some((g) => String(g.group_id || "") === selectedBeforeApply);
          if (selectedChangedDuringRequest && selectedBeforeApply && !selectedExistsInNext) {
            return;
          }

          get().setGroups(next);

          const cur = String(get().selectedGroupId || "").trim();
          const curExists = !!cur && next.some((g) => String(g.group_id || "") === cur);
          if (!curExists) {
            if (next.length > 0) {
              const persisted = loadSelectedGroupId();
              const persistedExists =
                !!persisted && next.some((g) => String(g.group_id || "") === persisted);
              const ordered = get().getOrderedGroups();
              const archived = get().archivedGroupIds;
              const fallback =
                ordered.find((group) => !archived.includes(group.group_id)) ?? ordered[0];
              const nextGroupId = persistedExists ? persisted : String(fallback?.group_id || "");
              get().setSelectedGroupId(nextGroupId);
            } else {
              groupViewCache.clear();
              get().setSelectedGroupId("");
            }
            return;
          }

          if (String(useComposerStore.getState().activeGroupId || "").trim() !== cur) {
            get().setSelectedGroupId(cur);
          } else {
            saveSelectedGroupId(cur);
          }

          const selectedId = get().selectedGroupId;
          const doc = get().groupDoc;
          if (doc && selectedId && String(doc.group_id || "") === String(selectedId || "")) {
            const meta =
              next.find((g) => String(g.group_id || "") === String(selectedId || "")) || null;
            if (meta) {
              const patch: Partial<GroupDoc> = {};
              if (typeof meta.state === "string" && meta.state !== doc.state)
                patch.state = meta.state;
              if (typeof meta.title === "string" && meta.title !== doc.title)
                patch.title = meta.title;
              if (typeof meta.topic === "string" && meta.topic !== doc.topic)
                patch.topic = meta.topic;
              if (meta.runtime_status?.available === false) {
                if (doc.running !== undefined) patch.running = undefined;
              } else if (typeof meta.running === "boolean" && meta.running !== doc.running)
                patch.running = meta.running;
              if (meta.runtime_status) {
                const curRT = doc.runtime_status;
                if (
                  !curRT ||
                  curRT.available !== meta.runtime_status.available ||
                  curRT.lifecycle_state !== meta.runtime_status.lifecycle_state ||
                  curRT.runtime_running !== meta.runtime_status.runtime_running ||
                  curRT.running_actor_count !== meta.runtime_status.running_actor_count
                ) {
                  patch.runtime_status = meta.runtime_status;
                }
              }
              if (Object.keys(patch).length > 0) {
                const nextDoc = { ...doc, ...patch };
                set({ groupDoc: nextDoc });
                saveGroupView(selectedId, { groupDoc: nextDoc });
              }
            }
          }
        }
      } catch (e) {
        console.error("Failed to refresh groups:", e);
      } finally {
        setRefreshGroupsInFlight(false);
        if (refreshGroupsQueued) {
          setRefreshGroupsQueued(false);
          void get().refreshGroups();
        }
      }
    },

    refreshActors: async (groupId?: string, opts?: { includeUnread?: boolean }) => {
      const gid = String(groupId || get().selectedGroupId || "").trim();
      if (!gid) return;
      const includeUnread = opts?.includeUnread !== false;
      if (refreshActorsInFlight.has(gid)) {
        const queuedIncludeUnread = refreshActorsQueued.get(gid) ?? false;
        refreshActorsQueued.set(gid, queuedIncludeUnread || includeUnread);
        return;
      }
      refreshActorsInFlight.add(gid);
      try {
        const actorsAtReadStart = shownActors(gid);
        const internalActorsAtReadStart = get().internalRuntimeActorsByGroup[gid] || [];
        const resp = await api.fetchActors(gid, includeUnread, undefined, {
          includeInternal: true,
        });
        if (resp.ok) {
          const split = splitFetchedActors(resp.result.actors || []);
          const prevActors = shownActors(gid);
          const prevInternalActors = get().internalRuntimeActorsByGroup[gid] || [];
          const nextActors = includeUnread
            ? reuseEqualActors(split.actors, prevActors, actorsAtReadStart)
            : mergeActorUnreadCounts(split.actors, prevActors, actorsAtReadStart);
          const nextInternalRuntimeActors = includeUnread
            ? reuseEqualActors(
                split.internalRuntimeActors,
                prevInternalActors,
                internalActorsAtReadStart,
              )
            : mergeActorUnreadCounts(
                split.internalRuntimeActors,
                prevInternalActors,
                internalActorsAtReadStart,
              );
          const current = get();
          const runtimeFallback =
            current.groupDoc?.group_id === gid
              ? current.groupDoc.runtime_status || null
              : current.groups.find((group) => String(group.group_id || "").trim() === gid)
                  ?.runtime_status || null;
          const runtimeStatus = deriveRuntimeStatusFromActors(
            [...nextActors, ...nextInternalRuntimeActors],
            runtimeFallback,
          );
          const nextGroups = patchGroupRuntimeStatus(current.groups, gid, runtimeStatus);
          const nextGroupDoc =
            current.selectedGroupId === gid && current.groupDoc
              ? {
                  ...current.groupDoc,
                  running: runtimeStatus.runtime_running,
                  state: runtimeStatus.lifecycle_state as GroupDoc["state"],
                  runtime_status: runtimeStatus,
                }
              : undefined;
          saveGroupView(gid, { actors: nextActors, groupDoc: nextGroupDoc });
          const patch: Partial<GroupState> = {};
          if (nextGroups !== current.groups) patch.groups = nextGroups;
          patch.internalRuntimeActorsByGroup = {
            ...current.internalRuntimeActorsByGroup,
            [gid]: nextInternalRuntimeActors,
          };
          if (current.selectedGroupId === gid) {
            patch.actors = nextActors;
            patch.selectedGroupActorsHydrating = false;
            patch.selectedGroupActorStatusProvisional = false;
            if (nextGroupDoc) patch.groupDoc = nextGroupDoc;
          }
          if (Object.keys(patch).length > 0) {
            set(patch);
          }
        }
      } catch (e) {
        console.error(`Failed to refresh actors for group=${gid}:`, e);
      } finally {
        const queuedIncludeUnread = refreshActorsQueued.get(gid);
        // Fallback clear: the success branch above only clears the spinner when
        // resp.ok. A failed/throwing refresh of the selected group must not leave
        // selectedGroupActorsHydrating stuck true (which would disable Send). Keep
        // cached runtime state provisional while a follow-up refresh is queued.
        if (get().selectedGroupId === gid) {
          set(
            queuedIncludeUnread === undefined
              ? { selectedGroupActorsHydrating: false, selectedGroupActorStatusProvisional: false }
              : { selectedGroupActorsHydrating: false },
          );
        }
        refreshActorsInFlight.delete(gid);
        if (queuedIncludeUnread !== undefined) {
          refreshActorsQueued.delete(gid);
          void get().refreshActors(gid, { includeUnread: queuedIncludeUnread });
        }
      }
    },

    refreshInternalRuntimeActors: async (groupId?: string) => {
      const gid = String(groupId || get().selectedGroupId || "").trim();
      if (!gid) return;
      const epoch = beginGroupRequestEpoch(internalActorsRequestEpochByGroup, gid);
      const inFlightKey = `internal:${gid}`;
      if (refreshActorsInFlight.has(inFlightKey)) return;
      refreshActorsInFlight.add(inFlightKey);
      try {
        const actorsAtReadStart = get().internalRuntimeActorsByGroup[gid] || [];
        const resp = await api.fetchActors(gid, false, undefined, { includeInternal: true });
        if (!resp.ok) return;
        if (!isLatestGroupRequestEpoch(internalActorsRequestEpochByGroup, gid, epoch)) return;
        const nextActors = splitFetchedActors(resp.result.actors || []).internalRuntimeActors;
        set((state) => ({
          internalRuntimeActorsByGroup: {
            ...state.internalRuntimeActorsByGroup,
            [gid]: reuseEqualActors(
              nextActors,
              state.internalRuntimeActorsByGroup[gid] || [],
              actorsAtReadStart,
            ),
          },
        }));
      } catch (e) {
        console.error(`Failed to refresh internal runtime actors for group=${gid}:`, e);
      } finally {
        refreshActorsInFlight.delete(inFlightKey);
      }
    },

    refreshSettings: async (groupId?: string) => {
      const gid = String(groupId || get().selectedGroupId || "").trim();
      if (!gid) return;
      const epoch = beginGroupRequestEpoch(settingsRequestEpochByGroup, gid);
      try {
        const resp = await api.fetchSettings(gid);
        if (!resp.ok) return;
        if (!isLatestGroupRequestEpoch(settingsRequestEpochByGroup, gid, epoch)) return;
        const nextSettings = resp.result.settings || null;
        saveGroupView(gid, { groupSettings: nextSettings });
        if (String(get().selectedGroupId || "").trim() === gid) {
          set({ groupSettings: nextSettings });
        }
      } catch (error) {
        console.error(`Failed to refresh settings for group=${gid}:`, error);
      }
    },

    refreshPresentation: async (groupId?: string) => {
      const gid = String(groupId || get().selectedGroupId || "").trim();
      if (!gid) return false;
      const epoch = beginGroupRequestEpoch(presentationRequestEpochByGroup, gid);
      try {
        const resp = await api.fetchPresentation(gid);
        if (!resp.ok) return false;
        if (!isLatestGroupRequestEpoch(presentationRequestEpochByGroup, gid, epoch)) return false;
        const nextPresentation = resp.result.presentation || null;
        saveGroupView(gid, { groupPresentation: nextPresentation });
        if (String(get().selectedGroupId || "").trim() === gid) {
          set({ groupPresentation: nextPresentation });
        }
        return true;
      } catch (error) {
        console.error(`Failed to refresh presentation for group=${gid}:`, error);
        return false;
      }
    },

    loadGroup: async (groupId: string) => {
      const gid = String(groupId || "").trim();
      if (!gid) return;
      const inFlight = loadGroupInFlight.get(gid);
      if (inFlight) return;
      abortStaleLoadGroupRequests(gid);
      const loadController = new AbortController();
      loadGroupAbortControllers.set(gid, loadController);
      const loadSignal = loadController.signal;

      const token = incrementLoadGroupToken();
      const isLatestSelection = () => get().selectedGroupId === gid && loadGroupToken === token;
      const commitViewPatch = (
        patch: Partial<
          Pick<
            GroupState,
            "groupDoc" | "actors" | "groupContext" | "groupSettings" | "groupPresentation"
          >
        >,
      ) => {
        saveGroupView(gid, patch);
        if (isLatestSelection()) {
          set(patch);
        }
      };
      const commitChatPatch = (patch: Partial<GroupChatBucket>) => {
        const cachePatch: Partial<Omit<GroupViewSnapshot, "cachedAt">> = {};
        if (patch.events !== undefined) cachePatch.events = patch.events;
        if (patch.hasMoreHistory !== undefined) cachePatch.hasMoreHistory = patch.hasMoreHistory;
        if (Object.keys(cachePatch).length > 0) {
          saveGroupView(gid, cachePatch);
        }
        if (isLatestSelection()) {
          set((state) => buildChatBucketPatch(state, gid, patch) ?? state);
        }
      };
      const state = get();
      const currentDocGroupId = String(state.groupDoc?.group_id || "").trim();
      const nextChatByGroup = ensureGroupChatBucket(state.chatByGroup, gid);
      const chatBucket = nextChatByGroup[gid] || EMPTY_CHAT_BUCKET;
      if (currentDocGroupId !== gid) {
        const primedState = buildPrimedGroupState(gid, state.groups);
        saveGroupView(gid, {
          groupDoc: primedState.groupDoc,
          events: chatBucket.events,
          actors: primedState.actors,
          groupContext: primedState.groupContext,
          groupSettings: primedState.groupSettings,
          groupPresentation: primedState.groupPresentation,
          hasMoreHistory: chatBucket.hasMoreHistory,
        });
        if (isLatestSelection()) {
          set({
            chatByGroup: nextChatByGroup,
            selectedGroupActorsHydrating: true,
            selectedGroupActorStatusProvisional: true,
            ...primedState,
          });
        }
      }

      const hydrateTailStatuses = async (events: LedgerEvent[]) => {
        const eventIds = events
          .filter((event) => event.kind === "chat.message")
          .map((event) => String(event.id || "").trim())
          .filter((eventId) => eventId);
        if (eventIds.length === 0) return;
        const statusesResp = await api.fetchLedgerStatuses(gid, eventIds);
        if (!statusesResp.ok || !isLatestSelection()) return;
        get().mergeEventStatuses(statusesResp.result.statuses || {}, gid);
      };

      const warmupRead = getGroupWarmupRead(gid);
      const showPromise = warmupRead
        ? warmupRead.then((result) => result.group)
        : api.fetchGroup(gid, { signal: loadSignal });
      const fetchTail = () =>
        api.fetchLedgerTail(gid, INITIAL_LEDGER_TAIL_LIMIT, {
          includeStatuses: false,
          signal: loadSignal,
        });
      const tailPromise = warmupRead
        ? warmupRead.then((result) => result.ledgerTail)
        : shouldDeferInitialTailRefresh(chatBucket)
          ? delayCachedTailRefresh(fetchTail, loadSignal)
          : fetchTail();
      // A warmup starts only for an uncached Group and does not prime its hidden runtimes.
      const actorsAtReadStart = warmupRead ? [] : shownActors(gid);
      const internalActorsAtReadStart = warmupRead
        ? []
        : get().internalRuntimeActorsByGroup[gid] || [];
      const actorsPromise = warmupRead
        ? warmupRead.then((result) => result.actors)
        : api.fetchActors(gid, false, { signal: loadSignal }, { includeInternal: true });
      const contextEpoch = beginContextRequest(gid);
      const settingsEpoch = beginGroupRequestEpoch(settingsRequestEpochByGroup, gid);

      void showPromise
        .then((show) => {
          if (show.ok) {
            commitViewPatch({ groupDoc: show.result.group });
            return;
          }

          const code = String(show.error?.code || "").trim();
          if (code === "group_not_found") {
            groupViewCache.delete(gid);
            set((state) => ({
              ...(buildChatBucketPatch(state, gid, {
                events: [],
                chatWindow: null,
                hasMoreHistory: false,
                hasLoadedTail: true,
                isLoadingHistory: false,
                isChatWindowLoading: false,
              }) || {}),
              ...(isLatestSelection()
                ? {
                    groupDoc: null,
                    actors: [],
                    groupContext: null,
                    groupSettings: null,
                    groupPresentation: null,
                  }
                : {}),
            }));
          }
        })
        .catch((error) => {
          console.error(`Failed to load group metadata for group=${gid}:`, error);
        });

      void tailPromise
        .then((tail) => {
          if (!tail.ok) {
            commitChatPatch({ hasLoadedTail: true });
            return;
          }
          const mergedEvents = mergeLedgerEvents(
            getGroupChatBucket(get().chatByGroup, gid).events,
            filterUiEvents(tail.result.events || []),
            Number.MAX_SAFE_INTEGER,
          );
          commitChatPatch({
            events: mergedEvents,
            hasMoreHistory: !!tail.result.has_more,
            hasLoadedTail: true,
          });
          void hydrateTailStatuses(mergedEvents).catch((error) => {
            console.error(`Failed to hydrate ledger statuses for group=${gid}:`, error);
          });
        })
        .catch((error) => {
          console.error(`Failed to load ledger tail for group=${gid}:`, error);
          commitChatPatch({ hasLoadedTail: true });
        });

      void actorsPromise
        .then((actorsResp) => {
          if (!actorsResp.ok) return;
          const split = splitFetchedActors(actorsResp.result.actors || []);
          // This read has no unread counts. Keep the ones shown until the deferred unread
          // refresh answers, as refreshActors does, so mail marks do not vanish and return.
          commitViewPatch({
            actors: mergeActorUnreadCounts(split.actors, shownActors(gid), actorsAtReadStart),
          });
          if (isLatestSelection()) {
            set((state) => ({
              internalRuntimeActorsByGroup: {
                ...state.internalRuntimeActorsByGroup,
                [gid]: mergeActorUnreadCounts(
                  split.internalRuntimeActors,
                  state.internalRuntimeActorsByGroup[gid] || [],
                  internalActorsAtReadStart,
                ),
              },
              selectedGroupActorsHydrating: false,
              selectedGroupActorStatusProvisional: false,
            }));
          }
        })
        .catch((error) => {
          console.error(`Failed to load actors for group=${gid}:`, error);
        })
        .finally(() => {
          // Recipient loading and runtime-status freshness are independent. A failed
          // initial read must not keep cached recipients disabled, but its cached
          // `running` values stay provisional until the full refresh finishes.
          if (isLatestSelection()) {
            set({ selectedGroupActorsHydrating: false });
          }
          scheduleDeferredUnreadRefresh(gid, () => {
            if (isLatestSelection()) {
              void get().refreshActors(gid, { includeUnread: true });
            }
          });
        });

      void api
        .fetchContext(gid, { detail: "overview", signal: loadSignal })
        .then((ctx) => {
          if (!ctx.ok) return;
          if (!isLatestContextRequest(gid, contextEpoch)) return;
          commitViewPatch({ groupContext: ctx.result as GroupContext });
        })
        .catch((error) => {
          console.error(`Failed to load context for group=${gid}:`, error);
        });

      void api
        .fetchSettings(gid, { signal: loadSignal })
        .then((settings) => {
          if (!settings.ok) return;
          if (!isLatestGroupRequestEpoch(settingsRequestEpochByGroup, gid, settingsEpoch)) return;
          commitViewPatch({ groupSettings: settings.result.settings || null });
        })
        .catch((error) => {
          console.error(`Failed to load settings for group=${gid}:`, error);
        });

      const initialLoad = Promise.allSettled([showPromise, actorsPromise]);
      const loadGroupDone = Promise.allSettled([showPromise, actorsPromise, tailPromise]).then(
        () => undefined,
      );
      loadGroupInFlight.set(gid, loadGroupDone);
      void initialLoad.then(() => {
        const timeout = window.setTimeout(() => {
          const presentationEpoch = beginGroupRequestEpoch(presentationRequestEpochByGroup, gid);
          void api
            .fetchPresentation(gid, { signal: loadSignal })
            .then((presentationResp) => {
              if (!presentationResp.ok) return;
              if (
                !isLatestGroupRequestEpoch(presentationRequestEpochByGroup, gid, presentationEpoch)
              )
                return;
              commitViewPatch({ groupPresentation: presentationResp.result.presentation || null });
            })
            .catch((error) => {
              console.error(`Failed to load presentation for group=${gid}:`, error);
            });
        }, 250);
        if (!isLatestSelection()) {
          window.clearTimeout(timeout);
        }
      });
      void loadGroupDone.finally(() => {
        if (loadGroupInFlight.get(gid) === loadGroupDone) {
          loadGroupInFlight.delete(gid);
        }
        if (loadGroupAbortControllers.get(gid) === loadController) {
          loadGroupAbortControllers.delete(gid);
        }
      });
    },

    warmGroup: async (groupId: string) => {
      const gid = String(groupId || "").trim();
      if (!gid) return;
      if (gid === String(get().selectedGroupId || "").trim()) return;
      if (warmGroupInFlight.has(gid)) return;
      if (getCachedGroupView(gid)) return;

      warmGroupInFlight.add(gid);
      try {
        const {
          group: show,
          ledgerTail: tail,
          actors: actorsResp,
        } = await startGroupWarmupRead(gid);

        const patch: Partial<Omit<GroupViewSnapshot, "cachedAt">> = {};
        if (show.ok) {
          patch.groupDoc = show.result.group;
        } else {
          patch.groupDoc = buildShellGroupDoc(gid, get().groups, null);
        }
        if (tail.ok) {
          patch.events = projectCrossGroupReceipts(filterUiEvents(tail.result.events || []));
          patch.hasMoreHistory = !!tail.result.has_more;
        }
        if (actorsResp.ok) {
          patch.actors = mergeActorUnreadCounts(
            splitFetchedActors(actorsResp.result.actors || []).actors,
            shownActors(gid),
            [],
          );
        }
        saveGroupView(gid, patch);
      } catch (error) {
        console.error(`Failed to warm group=${gid}:`, error);
      } finally {
        warmGroupInFlight.delete(gid);
      }
    },

    loadMoreHistory: async (groupId?: string) => {
      const gid = String(groupId || get().selectedGroupId || "").trim();
      if (!gid) return false;

      const bucket = getGroupChatBucket(get().chatByGroup, gid);
      if (bucket.isLoadingHistory || !bucket.hasMoreHistory) return false;

      const chatMessages = bucket.events.filter((event) => event.kind === "chat.message");
      const firstEvent = chatMessages[0];
      if (!firstEvent?.id) return false;

      set((state) => buildChatBucketPatch(state, gid, { isLoadingHistory: true }) ?? state);
      try {
        const resp = await api.fetchOlderMessages(gid, String(firstEvent.id), 50);
        if (resp.ok) {
          const olderChatEvents = projectFetchedChatEvents(resp.result.events || []);
          const currentBucket = getGroupChatBucket(get().chatByGroup, gid);
          const merged = mergeOlderLedgerEvents(currentBucket.events, olderChatEvents);
          const exhaustedHistory = olderChatEvents.length === 0 || merged.added === 0;
          // Atomic update: merge events + clear isLoadingHistory in a single set()
          // to avoid an intermediate rerender where events changed but isLoadingHistory
          // is still true, which would cause useLayoutEffect to skip scroll compensation
          // while the virtualizer already re-measured with the new (prepended) messages.
          set(
            (state) =>
              buildChatBucketPatch(state, gid, {
                events: merged.events,
                hasMoreHistory: exhaustedHistory ? false : !!resp.result.has_more,
                isLoadingHistory: false,
              }) ?? state,
          );
        } else {
          set((state) => buildChatBucketPatch(state, gid, { isLoadingHistory: false }) ?? state);
        }
      } catch {
        set((state) => buildChatBucketPatch(state, gid, { isLoadingHistory: false }) ?? state);
      }
    },

    openChatWindow: async (groupId: string, centerEventId: string) => {
      const gid = String(groupId || "").trim();
      const eid = String(centerEventId || "").trim();
      if (!gid || !eid) return false;
      useUIStore.getState().setGroupWorkView(gid, "messages");
      const epoch = beginGroupRequestEpoch(chatWindowRequestEpochByGroup, gid);

      set(
        (state) =>
          buildChatBucketPatch(state, gid, {
            isChatWindowLoading: true,
            chatWindow: {
              groupId: gid,
              centerEventId: eid,
              centerIndex: 0,
              events: [],
              hasMoreBefore: false,
              hasMoreAfter: false,
            },
          }) ?? state,
      );
      try {
        const resp = await api.fetchMessageWindow(gid, eid, { before: 30, after: 30 });
        // A newer request took over; what it shows is not this one's failure.
        if (!isLatestGroupRequestEpoch(chatWindowRequestEpochByGroup, gid, epoch)) return true;
        if (!resp.ok) {
          recordMessageJumpFailure(gid, eid, resp.error.httpStatus, resp.error.code);
          set((state) => buildChatBucketPatch(state, gid, { chatWindow: null }) ?? state);
          return false;
        }

        const events = projectFetchedChatEvents(resp.result.events || []);
        set(
          (state) =>
            buildChatBucketPatch(state, gid, {
              chatWindow: {
                groupId: gid,
                centerEventId: resp.result.center_id,
                centerIndex: resp.result.center_index,
                events,
                hasMoreBefore: !!resp.result.has_more_before,
                hasMoreAfter: !!resp.result.has_more_after,
              },
            }) ?? state,
        );
        return true;
      } finally {
        if (isLatestGroupRequestEpoch(chatWindowRequestEpochByGroup, gid, epoch)) {
          set((state) => buildChatBucketPatch(state, gid, { isChatWindowLoading: false }) ?? state);
        }
      }
    },

    loadMoreChatWindowAfter: async (groupId: string) => {
      const gid = String(groupId || "").trim();
      const original = get().chatByGroup[gid]?.chatWindow;
      const tailId = String(original?.events.at(-1)?.id || "").trim();
      if (!gid || !original || !original.hasMoreAfter || original.isLoadingAfter || !tailId) return;
      const centerId = original.centerEventId;
      const epoch = beginGroupRequestEpoch(chatWindowRequestEpochByGroup, gid);
      const currentWindow = (state: GroupState) => {
        const current = state.chatByGroup[gid]?.chatWindow;
        return isLatestGroupRequestEpoch(chatWindowRequestEpochByGroup, gid, epoch) &&
          current?.centerEventId === centerId &&
          current.events.at(-1)?.id === tailId
          ? current
          : null;
      };
      set((state) => {
        const current = currentWindow(state);
        return current
          ? (buildChatBucketPatch(state, gid, {
              chatWindow: { ...current, isLoadingAfter: true, afterError: false },
            }) ?? state)
          : state;
      });
      try {
        const response = await api.fetchMessageWindow(gid, tailId, { before: 0, after: 50 });
        if (
          !response.ok ||
          response.result.center_id !== tailId ||
          typeof response.result.has_more_after !== "boolean" ||
          !Array.isArray(response.result.events)
        )
          throw new Error("invalid context page");
        const events = projectFetchedChatEvents(response.result.events);
        if (events[0]?.id !== tailId || (response.result.has_more_after && events.length <= 1))
          throw new Error("invalid context page");
        set((state) => {
          const current = currentWindow(state);
          if (!current) return state;
          const ids = new Set(current.events.map((event) => event.id));
          const newer = events.slice(1);
          const duplicate = newer.some((event) => {
            if (!event.id || ids.has(event.id)) return true;
            ids.add(event.id);
            return false;
          });
          if (duplicate) {
            return (
              buildChatBucketPatch(state, gid, {
                chatWindow: { ...current, isLoadingAfter: false, afterError: true },
              }) ?? state
            );
          }
          return (
            buildChatBucketPatch(state, gid, {
              chatWindow: {
                ...current,
                events: [...current.events, ...newer],
                hasMoreAfter: response.result.has_more_after,
                isLoadingAfter: false,
                afterError: false,
              },
            }) ?? state
          );
        });
      } catch {
        set((state) => {
          const current = currentWindow(state);
          return current
            ? (buildChatBucketPatch(state, gid, {
                chatWindow: { ...current, isLoadingAfter: false, afterError: true },
              }) ?? state)
            : state;
        });
      }
    },

    closeChatWindow: (groupId?: string) =>
      set((state) => {
        const gid = String(groupId || state.selectedGroupId || "").trim();
        beginGroupRequestEpoch(chatWindowRequestEpochByGroup, gid);
        return (
          buildChatBucketPatch(state, gid, { chatWindow: null, isChatWindowLoading: false }) ??
          state
        );
      }),
  };
}
