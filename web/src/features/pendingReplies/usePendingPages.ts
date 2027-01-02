import { useCallback, useContext, useEffect, useRef, useState } from "react";
import { fetchLedgerStatuses } from "../../services/api";
import { fetchPendingReplies, type PendingReplyPage } from "../../services/api/pendingReplies";
import { mergeLedgerEventStatuses } from "../../stores/groupStoreCore";
import type { LedgerEvent, LedgerEventStatusPayload } from "../../types";
import { PendingSummaryContext } from "./context";
import { useResolvedReplyDrafts } from "./store";

type PageState = {
  key: string;
  events: LedgerEvent[];
  before: string | null;
  beforeAnchor: string | null;
  hasMore: boolean;
  loaded: boolean;
  loading: boolean;
  error: boolean;
  /** The error is the running daemon not having this operation. */
  daemonUnsupported: boolean;
  /** The Group refused the read: rows already shown are dropped, not kept for context. */
  accessDenied: boolean;
  /** Rows kept from before a failed read; only a later head read that succeeds verifies them. */
  unverified: boolean;
};

type Visit = {
  groupId: string;
  /** "now" reads without what the user put off; a visit never mixes the two readings. */
  view?: "now";
  /** A Now read failed and the summary was asked once whether snoozing can be read. */
  askedSummary?: boolean;
  state: PageState;
  controller: AbortController;
  pending: boolean;
  refreshQueued: boolean;
  /** The queued head read must also take its cursor from the new first page. */
  resetQueued?: boolean;
};

function empty(key: string): PageState {
  return {
    key,
    events: [],
    before: null,
    beforeAnchor: null,
    hasMore: false,
    loaded: false,
    loading: false,
    error: false,
    daemonUnsupported: false,
    accessDenied: false,
    unverified: false,
  };
}

/** The same refusals the summary treats as no access. */
const ACCESS_DENIED_CODES = [
  "auth_required",
  "unauthorized",
  "permission_denied",
  "forbidden",
  "read_only",
];

function errorCode(error: { code?: unknown } | undefined): string {
  return String(error?.code || "").toLowerCase();
}

/** The server orders by ledger position; timestamps cannot safely order these rows. */
function mergeChronological(
  old: LedgerEvent[],
  incoming: LedgerEvent[],
  direction: "head" | "older",
  anchor: string | null,
): LedgerEvent[] {
  if (direction === "older" && anchor) {
    // The cursor belongs to the oldest row of the preceding page, even when
    // earlier rows have been retained on screen after a head refresh.
    const incomingIds = new Set(incoming.map((event) => event.id));
    const remaining = old.filter((event) => !incomingIds.has(event.id));
    const position = remaining.findIndex((event) => event.id === anchor);
    if (position < 0) throw new Error("page anchor missing");
    return [...remaining.slice(0, position), ...incoming, ...remaining.slice(position)];
  }
  const oldIds = new Set(old.map((event) => event.id));
  const replacements = new Map(incoming.map((event) => [event.id, event]));
  let result = old.map((event) => replacements.get(event.id) ?? event);
  let additions: LedgerEvent[] = [];
  let shared = false;
  for (const event of incoming) {
    if (!oldIds.has(event.id)) {
      additions.push(event);
      continue;
    }
    shared = true;
    const index = result.findIndex((current) => current.id === event.id);
    result = [...result.slice(0, index), ...additions, ...result.slice(index)];
    additions = [];
  }
  return !shared && direction === "older" ? [...additions, ...result] : [...result, ...additions];
}

function checkedPage(page: PendingReplyPage, groupId: string): LedgerEvent[] {
  if (
    !page ||
    !Array.isArray(page.events) ||
    !page.statuses ||
    typeof page.statuses !== "object" ||
    typeof page.has_more !== "boolean" ||
    (page.has_more && (typeof page.before !== "string" || !page.before))
  )
    throw new Error("invalid page");
  const seen = new Set<string>();
  const events = page.events.map((event) => {
    if (
      !event ||
      typeof event.id !== "string" ||
      !event.id ||
      seen.has(event.id) ||
      event.kind !== "chat.message" ||
      (event.group_id && event.group_id !== groupId)
    )
      throw new Error("invalid event");
    seen.add(event.id);
    // Never accept status-shaped fields from a ledger record in place of the authoritative status.
    return { ...event, _user_request: undefined, _obligation_status: undefined };
  });
  return mergeLedgerEventStatuses(events, page.statuses);
}

/**
 * A visit is discarded on group/filter change; unsent drafts live in a separate store. With
 * `view` "now" the daemon leaves snoozed requests out before paging. When what is snoozed
 * changes (`snoozed`, the sorted IDs), the first page is read again from the start; the caller
 * hides snoozed rows at once, so nothing on screen jumps while it loads.
 */
export function usePendingPages(groupId: string, enabled: boolean, view?: "now", snoozed = "") {
  const summary = useContext(PendingSummaryContext);
  const refreshSummary = useRef<(() => void) | undefined>(undefined);
  refreshSummary.current = summary?.refresh;
  const active = !!summary && enabled && !!groupId;
  const key = active ? groupId : "";
  const [state, setState] = useState<PageState>(() => empty(key));
  useResolvedReplyDrafts(state.key === key && !state.unverified ? key : "", state.events);
  const visitRef = useRef<Visit | null>(null);
  const currentKey = useRef(key);
  currentKey.current = key;
  const revision = summary?.summaries[groupId]?.revision;
  const stateKind = summary?.summaries[groupId]?.state;
  const lastRevision = useRef<string | undefined>(undefined);
  // The first read of a visit already covers the revision seen when it starts.
  const mountRevision = useRef<string | undefined>(undefined);
  mountRevision.current =
    stateKind === "fresh" && revision ? JSON.stringify([groupId, revision]) : undefined;
  const readRef = useRef<
    (visit: Visit, direction: "head" | "older", reset?: boolean) => Promise<void | false>
  >(async () => {});

  const read = useCallback(async (visit: Visit, direction: "head" | "older", reset = false) => {
    const isCurrent = () =>
      visitRef.current === visit &&
      currentKey.current === visit.groupId &&
      !visit.controller.signal.aborted;
    if (!isCurrent()) return false;
    if (visit.pending) {
      if (direction === "head") {
        visit.refreshQueued = true;
        if (reset) visit.resetQueued = true;
      }
      return false;
    }
    if (direction === "older" && (!visit.state.hasMore || !visit.state.before)) return false;
    visit.pending = true;
    visit.state = {
      ...visit.state,
      loading: true,
      error: false,
      daemonUnsupported: false,
      accessDenied: false,
    };
    setState(visit.state);
    let daemonUnsupported = false;
    let accessDenied = false;
    try {
      const existingIds = new Set(visit.state.events.map((event) => event.id));
      const result = await fetchPendingReplies(
        visit.groupId,
        direction === "older" ? (visit.state.before ?? undefined) : undefined,
        { signal: visit.controller.signal },
        visit.view,
      );
      if (!isCurrent()) return;
      if (!result.ok) {
        if (direction === "older" && result.error.code === "cursor_stale") {
          visit.pending = false;
          await readRef.current(visit, "head", true);
          return;
        }
        daemonUnsupported = result.error.code === "unknown_op";
        accessDenied = ACCESS_DENIED_CODES.includes(errorCode(result.error));
        // Once per visit: if snoozing cannot be read now, the summary says so and the list is
        // read whole. Otherwise the error stays, with its retry, and no reading loops.
        if (visit.view && !visit.askedSummary && !accessDenied) {
          visit.askedSummary = true;
          refreshSummary.current?.();
        }
        throw new Error("read failed");
      }
      const page = result.result;
      const received = checkedPage(page, visit.groupId);
      const overlaps = received.some((event) => existingIds.has(event.id));
      if (direction === "older" && page.has_more && page.before === visit.state.before)
        throw new Error("cursor did not advance");

      const incomingIds = new Set(received.map((event) => event.id));
      const missing = visit.state.events.filter((event) => !incomingIds.has(event.id));
      let statuses: Record<string, LedgerEventStatusPayload> = {};
      if (direction === "head" && missing.length) {
        for (let offset = 0; offset < missing.length; offset += 1000) {
          const ids = missing
            .slice(offset, offset + 1000)
            .map((event) => event.id!)
            .filter(Boolean);
          const response = await fetchLedgerStatuses(visit.groupId, ids, {
            signal: visit.controller.signal,
            noCache: true,
          });
          if (!isCurrent()) return;
          if (!response.ok || !response.result?.statuses) {
            accessDenied = !response.ok && ACCESS_DENIED_CODES.includes(errorCode(response.error));
            throw new Error("status read failed");
          }
          statuses = { ...statuses, ...response.result.statuses };
        }
      }
      const previous =
        direction === "head"
          ? mergeLedgerEventStatuses(
              visit.state.events.map((event) =>
                incomingIds.has(event.id)
                  ? event
                  : { ...event, _user_request: undefined, _obligation_status: undefined },
              ),
              statuses,
            )
          : visit.state.events;
      const events = mergeChronological(previous, received, direction, visit.state.beforeAnchor);
      // If new requests filled an entire page since our last visit, there may
      // be a gap. Restart paging from the new head instead of silently skipping it.
      const cursorPage =
        direction === "older" || !visit.state.loaded || reset || !overlaps ? page : null;
      visit.state = {
        ...visit.state,
        events,
        before: cursorPage ? (cursorPage.before ?? null) : visit.state.before,
        beforeAnchor: cursorPage ? (received[0]?.id ?? null) : visit.state.beforeAnchor,
        hasMore: cursorPage ? cursorPage.has_more : visit.state.hasMore,
        loaded: true,
        loading: false,
        error: false,
        // A head read rechecks every kept row; an older page only adds rows.
        unverified: direction === "head" ? false : visit.state.unverified,
      };
      setState(visit.state);
    } catch {
      if (!isCurrent()) return;
      // Unverified old rows are retained for context, but cannot offer an answer. A refusal
      // drops them: the reader may no longer see this Group.
      visit.state = {
        ...visit.state,
        events: accessDenied
          ? []
          : visit.state.events.map((event) => ({
              ...event,
              _user_request: undefined,
              _obligation_status: undefined,
            })),
        loading: false,
        error: true,
        daemonUnsupported,
        accessDenied,
        unverified: true,
      };
      setState(visit.state);
    } finally {
      if (isCurrent()) {
        visit.pending = false;
        if (visit.refreshQueued) {
          const queuedReset = !!visit.resetQueued;
          visit.refreshQueued = false;
          visit.resetQueued = false;
          void readRef.current(visit, "head", queuedReset);
        }
      }
    }
  }, []);
  readRef.current = read;

  useEffect(() => {
    if (!active) {
      visitRef.current = null;
      setState(empty(""));
      return;
    }
    const visit: Visit = {
      groupId,
      ...(view ? { view } : {}),
      state: empty(groupId),
      controller: new AbortController(),
      pending: false,
      refreshQueued: false,
    };
    visitRef.current = visit;
    setState(visit.state);
    lastRevision.current = mountRevision.current;
    void readRef.current(visit, "head");
    return () => {
      visit.controller.abort();
      if (visitRef.current === visit) visitRef.current = null;
    };
  }, [active, groupId, view]);

  // Something was snoozed or came back: the first page is read again with a new cursor, and
  // rows kept on screen are checked as on any refresh.
  const lastSnoozed = useRef(snoozed);
  useEffect(() => {
    if (lastSnoozed.current === snoozed) return;
    lastSnoozed.current = snoozed;
    const visit = visitRef.current;
    if (visit && visit.groupId === groupId && visit.view) void readRef.current(visit, "head", true);
  }, [groupId, snoozed]);

  useEffect(() => {
    const visit = visitRef.current;
    if (!visit || visit.groupId !== groupId || stateKind !== "fresh" || !revision) return;
    const revisionKey = JSON.stringify([groupId, revision]);
    if (lastRevision.current === revisionKey) return;
    lastRevision.current = revisionKey;
    void readRef.current(visit, "head");
  }, [groupId, revision, stateKind]);

  const loadMore = useCallback(() => {
    const visit = visitRef.current;
    return visit ? readRef.current(visit, "older") : false;
  }, []);
  const refresh = useCallback(() => {
    const visit = visitRef.current;
    if (visit) void readRef.current(visit, "head");
  }, []);
  return { ...(state.key === key ? state : empty(key)), active, loadMore, refresh };
}
