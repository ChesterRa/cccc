import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { searchChatMessages } from "../../services/api";
import { onAuthChange } from "../../services/api/base";
import type { LedgerEvent } from "../../types";
import { hasMessageAttachments } from "./chatMessageFilters";

const PAGE_SIZE = 50;

/** What the Attachments view holds for one Group and sender filter. */
type AttachmentPages = {
  /** Messages with attachments, newest first. */
  events: LedgerEvent[];
  /** The oldest message the reads reached, with attachments or not: the next page reads before it. */
  before: string;
  /**
   * The newest message the last read of the newest page returned. Messages after it in the
   * loaded conversation are newer than every page; none were returned means any is newer.
   */
  head: string;
  hasMore: boolean;
  loaded: boolean;
};

const EMPTY_PAGES: AttachmentPages = {
  events: [],
  before: "",
  head: "",
  hasMore: false,
  loaded: false,
};

// The pages read so far, per Group and sender filter, show at once when the view opens again.
const keptPages = new Map<string, AttachmentPages>();
/** Where the reader left the list for a message's place in the chat, to come back to. */
export type AttachmentListReturn = {
  /** The message whose key left the list, to put focus back on. */
  eventId: string;
  /** The first row in view and its distance from the top of the view. */
  anchor: { id: string; top: number } | null;
};
const keptReturns = new Map<string, AttachmentListReturn>();
let authEpoch = 0;
onAuthChange(() => {
  authEpoch += 1;
  keptPages.clear();
  keptReturns.clear();
});
const getAuthEpoch = () => authEpoch;

/** Test support: forget what earlier visits kept. */
export function resetKeptAttachmentPages() {
  keptPages.clear();
  keptReturns.clear();
}

/**
 * Leaving the view any way but back from a message's place in the chat, such as another filter,
 * drops the place kept for it: opening the view again from its tab starts at the newest.
 */
export function forgetAttachmentListReturns() {
  keptReturns.clear();
}

/** Whether the view lists a message, under the sender filter given. */
function listed(event: LedgerEvent, senderIds: readonly string[]): boolean {
  return (
    !!event.id &&
    hasMessageAttachments(event) &&
    (!senderIds.length || senderIds.includes(event.by ?? ""))
  );
}

type Direction = "head" | "older";
type ReadState = {
  key: string;
  /** The sign-in the state was read under; a change shows nothing read before it. */
  epoch: number;
  pages: AttachmentPages;
  loading: Direction | null;
  error: Direction | null;
};
type Visit = {
  key: string;
  groupId: string;
  senders: string[];
  epoch: number;
  controller: AbortController;
  /** The read running, if any. */
  pending: Direction | null;
  /** A read of the newest page asked for while another read was running. */
  headQueued: boolean;
  /** An older page asked for while the newest page was being read. */
  olderQueued: boolean;
  retry: Direction | null;
};

/**
 * Messages with attachments across the Group's whole history, newest first, read a page at a
 * time from the daemon. Messages that arrive in the loaded conversation while the view is open
 * join at the top, without another read while the newest page reaches that conversation.
 */
export function useAttachmentMessages(
  groupId: string,
  senders: readonly string[],
  liveEvents: readonly LedgerEvent[],
) {
  const senderKey = JSON.stringify([...new Set(senders)].sort());
  const senderIds = useMemo<string[]>(() => JSON.parse(senderKey), [senderKey]);
  const key = JSON.stringify([groupId, senderIds]);
  const epoch = useSyncExternalStore(onAuthChange, getAuthEpoch);
  const [state, setState] = useState<ReadState>(() => ({
    key,
    epoch,
    pages: keptPages.get(key) ?? EMPTY_PAGES,
    loading: null,
    error: null,
  }));
  const visitRef = useRef<Visit | null>(null);

  const read = useCallback(async (visit: Visit, direction: Direction): Promise<void> => {
    const current = () =>
      visitRef.current === visit && !visit.controller.signal.aborted && visit.epoch === authEpoch;
    if (!current()) return;
    if (visit.pending) {
      if (direction === "head") visit.headQueued = true;
      // A second request for the same older page is answered by the one running.
      else if (visit.pending === "head") visit.olderQueued = true;
      return;
    }
    const pages = keptPages.get(visit.key) ?? EMPTY_PAGES;
    if (direction === "older" && (!pages.loaded || !pages.hasMore || !pages.before)) return;
    visit.pending = direction;
    visit.retry = null;
    setState({ key: visit.key, epoch: visit.epoch, pages, loading: direction, error: null });
    try {
      const response = await searchChatMessages(
        visit.groupId,
        "",
        {
          hasAttachments: true,
          byAny: visit.senders.length ? visit.senders : undefined,
          before: direction === "older" ? pages.before : undefined,
          limit: PAGE_SIZE,
          includeStatuses: false,
        },
        { signal: visit.controller.signal },
      );
      if (!current()) return;
      if (!response.ok) throw new Error(response.error?.message || "Request failed");
      const received = response.result.events;
      const hasMore = received.length > 0 && response.result.has_more;
      // Only messages with attachments are listed, whatever a page holds.
      const found = received.filter(hasMessageAttachments).reverse();
      const latest = keptPages.get(visit.key) ?? EMPTY_PAGES;
      let next: AttachmentPages;
      if (direction === "older") {
        if (hasMore && received[0]?.id === latest.before)
          throw new Error("Ledger cursor did not advance");
        const known = new Set(latest.events.map((event) => event.id));
        next = {
          ...latest,
          events: [...latest.events, ...found.filter((event) => !known.has(event.id))],
          before: received[0]?.id || latest.before,
          hasMore,
        };
      } else {
        const head = received.at(-1)?.id || "";
        const joins =
          latest.loaded &&
          hasMore &&
          !!latest.head &&
          received.some((event) => event.id === latest.head);
        if (joins) {
          // The newest page reaches the pages read before: add what is new on top.
          const fresh = new Map(found.map((event) => [event.id, event]));
          const known = new Set(latest.events.map((event) => event.id));
          next = {
            ...latest,
            events: [
              ...found.filter((event) => !known.has(event.id)),
              ...latest.events.map((event) => fresh.get(event.id) ?? event),
            ],
            head,
          };
        } else {
          // A first read, a history that fits one page, or more new messages since the last
          // visit than one page holds: start again from the newest, leaving no gap.
          next = { events: found, before: received[0]?.id || "", head, hasMore, loaded: true };
        }
      }
      keptPages.set(visit.key, next);
      setState({ key: visit.key, epoch: visit.epoch, pages: next, loading: null, error: null });
    } catch {
      if (!current()) return;
      visit.retry = direction;
      setState({
        key: visit.key,
        epoch: visit.epoch,
        pages: keptPages.get(visit.key) ?? EMPTY_PAGES,
        loading: null,
        error: direction,
      });
    } finally {
      if (visitRef.current === visit) {
        visit.pending = null;
        const queued = visit.headQueued ? "head" : visit.olderQueued ? "older" : null;
        if (queued === "head") visit.headQueued = false;
        if (queued === "older") visit.olderQueued = false;
        if (queued && current()) void read(visit, queued);
      }
    }
  }, []);

  useEffect(() => {
    const visit: Visit = {
      key,
      groupId,
      senders: senderIds,
      epoch,
      controller: new AbortController(),
      pending: null,
      headQueued: false,
      olderQueued: false,
      retry: null,
    };
    visitRef.current = visit;
    setState({ key, epoch, pages: keptPages.get(key) ?? EMPTY_PAGES, loading: null, error: null });
    // Kept pages show at once; the newest page is read again behind them.
    if (groupId) void read(visit, "head");
    return () => {
      visit.controller.abort();
      if (visitRef.current === visit) visitRef.current = null;
    };
  }, [epoch, groupId, key, read, senderIds]);

  // State from another Group, sender filter or sign-in is not shown.
  const current = state.key === key && state.epoch === epoch;
  const pages = current ? state.pages : (keptPages.get(key) ?? EMPTY_PAGES);
  const events = useMemo(() => {
    if (!pages.loaded) return pages.events;
    let start = 0;
    if (pages.head) {
      const index = liveEvents.findIndex((event) => event.id === pages.head);
      // The loaded conversation no longer reaches the pages; the next visit reads them again.
      if (index < 0) return pages.events;
      start = index + 1;
    }
    const known = new Set(pages.events.map((event) => event.id));
    const newer: LedgerEvent[] = [];
    for (let index = liveEvents.length - 1; index >= start; index -= 1) {
      const event = liveEvents[index];
      if (!known.has(event.id) && listed(event, senderIds)) newer.push(event);
    }
    return newer.length ? [...newer, ...pages.events] : pages.events;
  }, [liveEvents, pages, senderIds]);

  // When the newest page is older than all the loaded conversation holds, the conversation
  // cannot tell which of its messages are newer. A message with attachments arriving then
  // reads the newest page again, once for each such message.
  const askedFor = useRef("");
  const readingHead = current && state.loading === "head";
  useEffect(() => {
    if (!pages.loaded || !pages.head || readingHead) return;
    if (liveEvents.some((event) => event.id === pages.head)) return;
    const known = new Set(pages.events.map((event) => event.id));
    let arrival = "";
    for (let index = liveEvents.length - 1; index >= 0 && !arrival; index -= 1) {
      const event = liveEvents[index];
      if (!known.has(event.id) && listed(event, senderIds)) arrival = event.id ?? "";
    }
    if (!arrival || askedFor.current === arrival) return;
    askedFor.current = arrival;
    const visit = visitRef.current;
    if (visit?.key === key) void read(visit, "head");
  }, [key, liveEvents, pages, read, readingHead, senderIds]);

  const loadMore = useCallback(() => {
    const visit = visitRef.current;
    if (visit?.key === key) void read(visit, "older");
  }, [key, read]);
  const retry = useCallback(() => {
    const visit = visitRef.current;
    if (visit?.key === key) void read(visit, visit.retry ?? "head");
  }, [key, read]);
  const leaveFor = useCallback(
    (place: AttachmentListReturn) => {
      keptReturns.set(key, place);
    },
    [key],
  );
  // Taken once: opening the view again from its tab starts at the newest.
  const takeReturn = useCallback(() => {
    const place = keptReturns.get(key) ?? null;
    keptReturns.delete(key);
    return place;
  }, [key]);

  return {
    /** Identifies the Group and sender filter the rows belong to. */
    key,
    events,
    loaded: pages.loaded,
    /** The read running: the newest page or an older one. */
    loading: current ? state.loading : null,
    /** The read that failed, which retry repeats. */
    error: current ? state.error : null,
    hasMore: pages.hasMore,
    loadMore,
    retry,
    /** Remember the reader's place before opening a message's place in the chat. */
    leaveFor,
    takeReturn,
  };
}
