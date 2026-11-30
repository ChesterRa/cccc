import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { useTranslation } from "react-i18next";
import { apiJson } from "../services/api";
import { onAuthChange } from "../services/api/base";
import { Actor, LedgerEvent } from "../types";
import { formatFullTime, formatTime } from "../utils/time";
import { classNames } from "../utils/classNames";
import { useCopyFeedback } from "../hooks/useCopyFeedback";
import { useActorDisplayNameMap } from "../hooks/useActorDisplayName";
import { useChatObscuringView } from "../hooks/useChatObscuringView";
import { ChevronDownIcon, CloseIcon, CopyIcon, ExpandIcon, ReplyIcon, SearchIcon } from "./Icons";
import { Button } from "./ui/button";
import { IconButton } from "./ui/icon-button";
import { Input } from "./ui/input";
import { SegmentedChoice } from "./ui/segmented-choice";
import { SelectMenu } from "./ui/select-menu";
import { getMessageInsight } from "../utils/messagePerspective";
import { useGroupTaskIndex } from "../hooks/chat/useGroupTaskIndex";

type KindFilter = "all" | "chat" | "notify";
type TimeFilter = "" | "today" | "7d" | "30d" | "custom";
/** What the controls show; resolved into a criteria snapshot when a search runs. */
type FilterState = {
  kind: KindFilter;
  by: string;
  to: string;
  time: TimeFilter;
  fromDate: string;
  toDate: string;
  task: string;
};
/** One search's resolved request; "load older" reuses it so every page has the same bounds. */
type SearchCriteria = {
  query: string;
  kind: KindFilter;
  by: string;
  to: string;
  since: string;
  until: string;
  taskId: string;
};

const DEFAULT_FILTERS: FilterState = {
  kind: "all",
  by: "",
  to: "",
  time: "",
  fromDate: "",
  toDate: "",
  task: "",
};

function isFiltered(filters: FilterState): boolean {
  return (
    filters.kind !== "all" ||
    !!filters.by ||
    !!filters.to ||
    (!!filters.time && (filters.time !== "custom" || !!filters.fromDate || !!filters.toDate)) ||
    !!filters.task.trim()
  );
}

/** Local midnight of a `YYYY-MM-DD` date input value, or null when it is not a date. */
function localDay(value: string, offsetDays = 0): Date | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return null;
  return new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]) + offsetDays);
}

/**
 * The last instant of a local day as RFC3339. The daemon compares inclusive bounds at
 * sub-millisecond precision, so the next local midnight minus one second is padded with nines
 * (Date has only milliseconds, and a fixed 24 h would be wrong across a DST change).
 */
function endOfLocalDay(value: string): string {
  const next = localDay(value, 1);
  if (!next) return "";
  return new Date(next.getTime() - 1000).toISOString().replace(/\.\d{3}Z$/, ".999999999Z");
}

type TimeBounds = { since: string; until: string } | { error: "dateOrder" };

function resolveTime(filters: FilterState, now: Date): TimeBounds {
  const daysAgo = (days: number) => new Date(now.getTime() - days * 86_400_000).toISOString();
  switch (filters.time) {
    case "today":
      return {
        since: new Date(now.getFullYear(), now.getMonth(), now.getDate()).toISOString(),
        until: "",
      };
    case "7d":
      return { since: daysAgo(7), until: "" };
    case "30d":
      return { since: daysAgo(30), until: "" };
    case "custom": {
      const from = localDay(filters.fromDate);
      const to = localDay(filters.toDate);
      if (from && to && from > to) return { error: "dateOrder" };
      return { since: from ? from.toISOString() : "", until: endOfLocalDay(filters.toDate) };
    }
    default:
      return { since: "", until: "" };
  }
}

type SearchPanelProps = {
  groupId: string;
  actors: Actor[];
  onReply: (ev: LedgerEvent) => void;
  onJumpToMessage?: (eventId: string) => void;
  onClose: () => void;
};

function formatEventText(ev: LedgerEvent): string {
  if (ev.kind === "chat.message" && ev.data && typeof ev.data === "object") {
    const d = ev.data as Record<string, unknown>;
    return typeof d.text === "string" ? d.text : "";
  }
  if (ev.kind === "system.notify" && ev.data && typeof ev.data === "object") {
    const d = ev.data as Record<string, unknown>;
    const kind = typeof d.kind === "string" ? d.kind : "info";
    const title = typeof d.title === "string" ? d.title : "";
    const message = typeof d.message === "string" ? d.message : "";
    const targetId = typeof d.target_actor_id === "string" ? d.target_actor_id : "";
    const target = targetId ? ` → ${targetId}` : "";
    return `[${kind}]${target}: ${title}${message ? ` - ${message}` : ""}`;
  }
  return String(ev.kind || "event");
}

/**
 * Attachment names and linked tasks shown under a chat result: the daemon also matches the
 * keywords against them, so a result found through one shows why.
 */
function formatEventExtras(ev: LedgerEvent): string[] {
  if (ev.kind !== "chat.message" || !ev.data || typeof ev.data !== "object") return [];
  const d = ev.data as Record<string, unknown>;
  const records = (value: unknown) =>
    Array.isArray(value)
      ? value.filter((item): item is Record<string, unknown> => !!item && typeof item === "object")
      : [];
  const text = (value: unknown) => (typeof value === "string" ? value.trim() : "");
  const files = records(d.attachments)
    .map((item) => text(item.title) || text(item.path).split(/[\\/]/).pop() || "")
    .filter(Boolean);
  const tasks = records(d.refs)
    .filter((item) => text(item.kind) === "task_ref")
    .map((item) => [text(item.task_id), text(item.title)].filter(Boolean).join(" · "))
    .filter(Boolean);
  return [...files, ...tasks];
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Marks every occurrence of each space-separated term, as the daemon matches them. */
function highlightText(text: string, query: string): ReactNode {
  const terms = [...new Set((query || "").toLowerCase().split(/\s+/).filter(Boolean))].sort(
    (a, b) => b.length - a.length,
  );
  if (!terms.length) return text;
  const pattern = new RegExp(`(${terms.map(escapeRegExp).join("|")})`, "gi");
  return text.split(pattern).map((part, index) =>
    index % 2 === 1 ? (
      <mark
        key={`m${index}`}
        className="px-0.5 rounded bg-amber-200 text-amber-900 dark:bg-amber-500/20 dark:text-amber-200"
        data-search-match
      >
        {part}
      </mark>
    ) : (
      part
    ),
  );
}

function searchTerms(query: string): string[] {
  return [...new Set((query || "").toLowerCase().split(/\s+/).filter(Boolean))];
}

function matchesAny(text: string, terms: string[]): boolean {
  const lower = text.toLowerCase();
  return terms.some((term) => lower.includes(term));
}

/**
 * The text a result row shows: whitespace collapsed to one line, starting a little before the
 * first matching word so that the match is inside the two visible lines.
 */
function snippetOf(text: string, terms: string[]): string {
  const flat = text.replace(/\s+/g, " ").trim();
  if (!terms.length) return flat;
  const lower = flat.toLowerCase();
  let first = -1;
  for (const term of terms) {
    const at = lower.indexOf(term);
    if (at >= 0 && (first < 0 || at < first)) first = at;
  }
  const lead = 24;
  return first > lead ? `…${flat.slice(first - lead)}` : flat;
}

function recipientsOf(ev: LedgerEvent): string[] {
  if (!ev.data || typeof ev.data !== "object") return [];
  const to = (ev.data as Record<string, unknown>).to;
  return Array.isArray(to)
    ? to.map((item) => (typeof item === "string" ? item.trim() : "")).filter(Boolean)
    : [];
}

/** What a closed search leaves behind, per Group, for this page session. */
type KeptSearch = {
  query: string;
  filters: FilterState;
  results: LedgerEvent[];
  hasMore: boolean;
  searchedQuery: string | null;
  searchedTaskId: string;
  currentId: string;
  lastSearch: SearchCriteria | null;
  pending: boolean;
  scrollTop: number;
};
// Closing search and opening it again continues where the reader left off.
const keptSearches = new Map<string, KeptSearch>();
let searchAuthEpoch = 0;
onAuthChange(() => {
  searchAuthEpoch += 1;
  keptSearches.clear();
});
const getSearchAuthEpoch = () => searchAuthEpoch;

/** Search state, filters and results, shown in place of the messages they search. */
function SearchBody({
  authEpoch,
  groupId,
  actors,
  onReply,
  onJumpToMessage,
  onClose,
  inputRef,
  collapsed = false,
  onCollapsedChange,
}: SearchPanelProps & {
  authEpoch: number;
  inputRef: RefObject<HTMLInputElement | null>;
  /** After a result opens, search shrinks to one line so the message shows. */
  collapsed?: boolean;
  onCollapsedChange?: (collapsed: boolean) => void;
}) {
  const copyWithFeedback = useCopyFeedback();
  const [query, setQuery] = useState(() => keptSearches.get(groupId)?.query ?? "");
  const [filters, setFilters] = useState<FilterState>(
    () => keptSearches.get(groupId)?.filters ?? DEFAULT_FILTERS,
  );
  const [filterError, setFilterError] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const taskIndex = useGroupTaskIndex(groupId, true);

  const [results, setResults] = useState<LedgerEvent[]>(
    () => keptSearches.get(groupId)?.results ?? [],
  );
  const [hasMore, setHasMore] = useState(() => keptSearches.get(groupId)?.hasMore ?? false);
  // The result last opened in the transcript; it stays marked.
  const [currentId, setCurrentId] = useState(() => keptSearches.get(groupId)?.currentId ?? "");
  const { t, i18n } = useTranslation("chat");
  const listRef = useRef<HTMLOListElement | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const scrollTop = useRef(0);

  const actorIds = useMemo(() => {
    const ids = actors.map((a) => String(a.id || "")).filter(Boolean);
    ids.sort();
    return ids;
  }, [actors]);

  // Display name for an actor id; "user" is the reader, "system" the product.
  const displayNameMap = useActorDisplayNameMap(actors);
  const getDisplayName = (id: string) => {
    if (id === "user") return t("messageAuthorYou");
    if (id === "system") return t("searchSenderSystem");
    return displayNameMap.get(id) || id;
  };

  const requestId = useRef(0);
  const lastSearch = useRef<SearchCriteria | null>(keptSearches.get(groupId)?.lastSearch ?? null);
  const [searchedQuery, setSearchedQuery] = useState<string | null>(
    () => keptSearches.get(groupId)?.searchedQuery ?? null,
  );
  // The task ID the shown results were filtered by, to mark a typed task as not yet applied.
  const [searchedTaskId, setSearchedTaskId] = useState(
    () => keptSearches.get(groupId)?.searchedTaskId ?? "",
  );

  // The latest state, saved for this Group when the search closes or the Group changes.
  const snapshot = useRef<Omit<KeptSearch, "lastSearch" | "scrollTop">>(null!);
  snapshot.current = {
    query,
    filters,
    results,
    hasMore,
    searchedQuery,
    searchedTaskId,
    currentId,
    pending: busy,
  };

  useLayoutEffect(() => {
    const kept = keptSearches.get(groupId);
    setQuery(kept?.query ?? "");
    setFilters(kept?.filters ?? DEFAULT_FILTERS);
    setResults(kept?.results ?? []);
    setHasMore(kept?.hasMore ?? false);
    setSearchedQuery(kept?.searchedQuery ?? null);
    setSearchedTaskId(kept?.searchedTaskId ?? "");
    setCurrentId(kept?.currentId ?? "");
    lastSearch.current = kept?.lastSearch ?? null;
    setError("");
    setBusy(false);
    setFilterError("");
    scrollTop.current = kept?.scrollTop ?? 0;
    if (scrollRef.current) scrollRef.current.scrollTop = scrollTop.current;
    // A search still running when it closed runs again, since its answer was dropped.
    if (kept?.pending && kept.lastSearch) void doSearch(kept.lastSearch);
    return () => {
      // A closed search or another Group must never receive an older response.
      requestId.current += 1;
      // An auth change clears old snapshots before React unmounts this view.
      if (authEpoch !== searchAuthEpoch) return;
      keptSearches.set(groupId, {
        ...snapshot.current,
        lastSearch: lastSearch.current,
        scrollTop: scrollTop.current,
      });
    };
    // doSearch reads only refs and setters for the restored criteria.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [authEpoch, groupId]);

  const doSearch = async (criteria: SearchCriteria, before?: string) => {
    if (!groupId || authEpoch !== searchAuthEpoch) return;
    const id = ++requestId.current;
    const isCurrent = () => id === requestId.current && authEpoch === searchAuthEpoch;
    lastSearch.current = criteria;
    setBusy(true);
    setError("");
    if (!before) {
      setResults([]);
      setHasMore(false);
      setCurrentId("");
      setSearchedQuery(criteria.query);
      setSearchedTaskId(criteria.taskId);
    }
    try {
      // "All" means what a reader sees: chat and notifications, not internal ledger events.
      const params = new URLSearchParams({
        q: criteria.query,
        kind: criteria.kind === "all" ? "messages" : criteria.kind,
        limit: "50",
      });
      if (criteria.by) params.set("by", criteria.by);
      if (criteria.to) params.set("to", criteria.to);
      if (criteria.since) params.set("since_ts", criteria.since);
      if (criteria.until) params.set("until_ts", criteria.until);
      if (criteria.taskId) params.set("task_id", criteria.taskId);
      if (before) params.set("before", before);
      const resp = await apiJson<{ events: LedgerEvent[]; has_more: boolean; count: number }>(
        `/api/v1/groups/${encodeURIComponent(groupId)}/ledger/search?${params.toString()}`,
      );
      if (!isCurrent()) return;
      if (!resp.ok) {
        setError(resp.error?.message || t("searchFailed"));
        return;
      }
      const events = resp.result.events || [];
      setHasMore(!!resp.result.has_more);
      setResults((previous) => (before ? events.concat(previous) : events));
    } catch {
      if (isCurrent()) setError(t("searchFailed"));
    } finally {
      if (isCurrent()) setBusy(false);
    }
  };

  /**
   * A task ID as typed (any case), or a title that names exactly one task. A well-formed ID is
   * taken as is, even when the current index lacks it: messages about archived or deleted tasks
   * stay in the history and remain findable by their ID.
   */
  const resolveTask = (value: string): string | null => {
    const typed = value.trim();
    if (!typed) return "";
    const id = /^t(\d+)$/i.exec(typed);
    if (id) return `T${id[1]}`;
    const lower = typed.toLowerCase();
    const titled = taskIndex.entries.filter((entry) => entry.title.trim().toLowerCase() === lower);
    return titled.length === 1 ? titled[0].id : null;
  };

  /** Runs a search with these filters, or shows why it cannot (and leaves the results alone). */
  const runSearch = (queryText: string, state: FilterState) => {
    const taskId = resolveTask(state.task);
    if (taskId === null) {
      setFilterError(t("searchTaskNotFound"));
      return;
    }
    const time = resolveTime(state, new Date());
    if ("error" in time) {
      setFilterError(t("searchDateOrder"));
      return;
    }
    setFilterError("");
    void doSearch({
      query: queryText,
      kind: state.kind,
      by: state.by,
      to: state.to,
      since: time.since,
      until: time.until,
      taskId,
    });
  };

  /** A filter change re-runs the shown search, or starts one when a filter is now set. */
  const filterSearch = (next: Partial<FilterState>) => {
    const state = { ...filters, ...next };
    setFilters(state);
    if (lastSearch.current) runSearch(lastSearch.current.query, state);
    else if (isFiltered(state)) runSearch(query.trim(), state);
  };
  const clearFilters = () => {
    setFilters(DEFAULT_FILTERS);
    setFilterError("");
    if (lastSearch.current) runSearch(lastSearch.current.query, DEFAULT_FILTERS);
  };
  const loadOlder = () => {
    const before = results[0]?.id;
    if (before && lastSearch.current) void doSearch(lastSearch.current, before);
  };

  const rows = () =>
    Array.from(listRef.current?.querySelectorAll<HTMLElement>("[data-search-row]") || []);
  const onRowKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    const list = rows();
    const at = list.indexOf(event.currentTarget);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = at + (event.key === "ArrowDown" ? 1 : -1);
      if (next < 0) inputRef.current?.focus();
      else list[Math.min(next, list.length - 1)]?.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      inputRef.current?.focus();
    }
  };
  // A result opened from the list unmounts the row that had focus; the bar's way back to the
  // results takes it, so Escape and the keyboard stay in search.
  const barRef = useRef<HTMLDivElement | null>(null);
  const focusBar = useRef(false);
  useEffect(() => {
    if (!collapsed || !focusBar.current) return;
    focusBar.current = false;
    barRef.current?.querySelector<HTMLElement>("[data-search-expand]")?.focus();
  }, [collapsed]);
  const openResult = (eventId: string, fromList = false) => {
    if (!onJumpToMessage) return;
    setCurrentId(eventId);
    onJumpToMessage(eventId);
    focusBar.current = fromList;
    onCollapsedChange?.(true);
  };
  const copyLink = (eventId: string) => {
    const url = new URL(window.location.origin + window.location.pathname);
    url.searchParams.set("group", groupId);
    url.searchParams.set("event", eventId);
    url.searchParams.set("tab", "chat");
    void copyWithFeedback(url.toString(), {
      successMessage: t("linkCopied"),
      errorMessage: t("common:copyFailed"),
    });
  };

  const terms = searchTerms(searchedQuery || "");
  // Newest first; "load older" appends below.
  const ordered = [...results].reverse();
  const control = "h-8 min-h-8 pointer-coarse:h-9 pointer-coarse:min-h-9";
  const activeFilter = "border-[var(--color-text-primary)] font-semibold";
  const senderOptions = [
    { value: "", label: t("searchAnySender") },
    { value: "user", label: t("messageAuthorYou") },
    { value: "system", label: t("searchSenderSystem") },
    ...actorIds.map((id) => ({ value: id, label: getDisplayName(id) })),
  ];
  const recipientOptions = [
    { value: "", label: t("searchAnyRecipient") },
    { value: "user", label: t("messageAuthorYou") },
    ...actorIds.map((id) => ({ value: id, label: getDisplayName(id) })),
  ];
  const timeOptions: Array<{ value: TimeFilter; label: string }> = [
    { value: "", label: t("searchAnyTime") },
    { value: "today", label: t("searchTimeToday") },
    { value: "7d", label: t("searchTimeLast7Days") },
    { value: "30d", label: t("searchTimeLast30Days") },
    { value: "custom", label: t("searchTimeCustom") },
  ];

  if (collapsed) {
    // Openable results, newest first, as the list shows them; the bar steps through them.
    const openable = onJumpToMessage
      ? ordered.filter((ev) => ev.kind === "chat.message" && ev.id)
      : [];
    const at = openable.findIndex((ev) => String(ev.id) === currentId);
    const step = (delta: number) => {
      const next = openable[at + delta];
      if (next?.id) openResult(String(next.id));
    };
    return (
      <div
        ref={barRef}
        className="flex h-10 min-w-0 items-center gap-1 pl-1 max-md:h-11"
        data-search-bar
      >
        <SearchIcon size={15} className="shrink-0 text-[var(--color-text-tertiary)]" aria-hidden />
        <span className="min-w-0 flex-1 truncate text-sm text-[var(--color-text-primary)]">
          {searchedQuery || t("searchFilteredResults")}
        </span>
        <span
          className="shrink-0 font-mono text-xs text-[var(--color-text-secondary)]"
          role="status"
        >
          {at >= 0 ? `${at + 1}/${openable.length}${hasMore ? "+" : ""}` : ""}
        </span>
        <IconButton
          label={t("searchNewerResult")}
          size="sm"
          variant="ghost"
          disabled={at <= 0}
          onClick={() => step(-1)}
        >
          <ChevronDownIcon size={15} className="rotate-180" />
        </IconButton>
        <IconButton
          label={t("searchOlderResult")}
          size="sm"
          variant="ghost"
          disabled={at < 0 || at >= openable.length - 1}
          onClick={() => step(1)}
        >
          <ChevronDownIcon size={15} />
        </IconButton>
        <IconButton
          label={t("searchShowResults")}
          size="sm"
          variant="ghost"
          data-search-expand
          onClick={() => onCollapsedChange?.(false)}
        >
          <ExpandIcon size={15} />
        </IconButton>
        <IconButton label={t("exitSearch")} size="sm" variant="ghost" onClick={onClose}>
          <CloseIcon size={15} />
        </IconButton>
      </div>
    );
  }

  return (
    <>
      <form
        className="shrink-0 space-y-2 border-b border-[var(--glass-border-subtle)] py-2.5"
        onSubmit={(event) => {
          event.preventDefault();
          runSearch(query.trim(), filters);
        }}
      >
        <div className="flex min-w-0 items-center gap-1">
          <div className="relative min-w-0 flex-1">
            <label htmlFor="message-search-query" className="sr-only">
              {t("query")}
            </label>
            <SearchIcon
              size={15}
              className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--color-text-tertiary)]"
              aria-hidden="true"
            />
            <Input
              id="message-search-query"
              ref={inputRef}
              type="search"
              enterKeyHint="search"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                // The form has no submit button, so Enter is handled here (not while composing).
                if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                  event.preventDefault();
                  runSearch(query.trim(), filters);
                } else if (event.key === "ArrowDown") {
                  const first = rows()[0];
                  if (first) {
                    event.preventDefault();
                    first.focus();
                  }
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  if (query) setQuery("");
                  else onClose();
                }
              }}
              className={classNames(control, "w-full min-w-0 pl-8")}
              placeholder={t("searchPlaceholder")}
              aria-busy={busy}
            />
          </div>
          <IconButton label={t("exitSearch")} size="sm" variant="ghost" onClick={onClose}>
            <CloseIcon size={16} />
          </IconButton>
        </div>
        <div
          className="flex min-w-0 flex-nowrap items-center gap-1.5 overflow-x-auto max-sm:gap-1"
          data-search-filters
          onFocusCapture={(event) => {
            const row = event.currentTarget;
            const target = event.target;
            if (!(target instanceof HTMLElement) || !row.contains(target)) return;
            if (!target.matches(":focus-visible")) return;
            requestAnimationFrame(() => {
              if (document.activeElement !== target) return;
              const rowRect = row.getBoundingClientRect();
              const elRect = target.getBoundingClientRect();
              const overshootRight = elRect.right - rowRect.right;
              const overshootLeft = rowRect.left - elRect.left;
              if (overshootRight > 0) row.scrollLeft += overshootRight;
              else if (overshootLeft > 0) row.scrollLeft -= overshootLeft;
            });
          }}
        >
          <div className="shrink-0">
            <SegmentedChoice<KindFilter>
              ariaLabel={t("kind")}
              value={filters.kind}
              fill={false}
              options={[
                { value: "all", label: t("kindAll") },
                { value: "chat", label: t("kindChat") },
                { value: "notify", label: t("kindNotify") },
              ]}
              onChange={(kind) => filterSearch({ kind })}
            />
          </div>
          <SelectMenu
            value={filters.by}
            options={senderOptions}
            onChange={(by) => filterSearch({ by })}
            ariaLabel={t("by")}
            align="start"
            className={classNames(
              control,
              "shrink-0 px-2.5 text-xs max-sm:px-1.5",
              filters.by && activeFilter,
            )}
            triggerProps={{ "data-search-filter": "by" }}
          />
          <SelectMenu
            value={filters.to}
            options={recipientOptions}
            onChange={(to) => filterSearch({ to })}
            ariaLabel={t("searchRecipient")}
            align="start"
            className={classNames(
              control,
              "shrink-0 px-2.5 text-xs max-sm:px-1.5",
              filters.to && activeFilter,
            )}
            triggerProps={{ "data-search-filter": "to" }}
          />
          <SelectMenu
            value={filters.time}
            options={timeOptions}
            onChange={(time) => filterSearch({ time })}
            ariaLabel={t("searchTime")}
            align="start"
            className={classNames(
              control,
              "shrink-0 px-2.5 text-xs max-sm:px-1.5",
              filters.time && activeFilter,
            )}
            triggerProps={{ "data-search-filter": "time" }}
          />
          <Input
            value={filters.task}
            list="message-search-tasks"
            aria-label={t("searchTask")}
            onChange={(event) => {
              const value = event.target.value;
              // Picking a suggestion or emptying the field applies at once; typed text applies
              // on Enter.
              if (!value.trim() || taskIndex.byId.has(value)) filterSearch({ task: value });
              else setFilters((previous) => ({ ...previous, task: value }));
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                event.preventDefault();
                runSearch(query.trim(), filters);
              }
            }}
            placeholder={t("searchTaskPlaceholder")}
            className={classNames(
              control,
              "w-28 shrink-0 px-2.5 py-1 text-xs",
              filters.task.trim() && activeFilter,
            )}
            data-search-filter="task"
          />
          <datalist id="message-search-tasks">
            {taskIndex.entries.map((entry) => (
              <option key={entry.id} value={entry.id} label={entry.title} />
            ))}
          </datalist>
          {isFiltered(filters) && (
            <button
              type="button"
              className="shrink-0 whitespace-nowrap px-1.5 text-xs text-[var(--color-text-secondary)] underline-offset-2 hover:text-[var(--color-text-primary)] hover:underline"
              onClick={clearFilters}
            >
              {t("searchClearFilters")}
            </button>
          )}
        </div>
        {filters.time === "custom" && (
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <Input
              type="date"
              value={filters.fromDate}
              max={filters.toDate || undefined}
              onChange={(event) => filterSearch({ fromDate: event.target.value })}
              aria-label={t("searchDateFrom")}
              className={classNames(control, "w-36 min-w-0 py-1 text-xs")}
            />
            <span className="text-xs text-[var(--color-text-tertiary)]">–</span>
            <Input
              type="date"
              value={filters.toDate}
              min={filters.fromDate || undefined}
              onChange={(event) => filterSearch({ toDate: event.target.value })}
              aria-label={t("searchDateTo")}
              className={classNames(control, "w-36 min-w-0 py-1 text-xs")}
            />
          </div>
        )}
        {filterError ? (
          <p role="alert" className="text-xs text-rose-600 dark:text-rose-400">
            {filterError}
          </p>
        ) : searchedQuery !== null &&
          filters.task.trim() &&
          resolveTask(filters.task) !== searchedTaskId ? (
          <p className="text-xs text-[var(--color-text-tertiary)]">{t("searchTaskPending")}</p>
        ) : filters.task.trim() && filters.kind !== "chat" ? (
          <p className="text-xs text-[var(--color-text-tertiary)]">{t("searchTaskChatOnly")}</p>
        ) : null}
      </form>

      {error && (
        <div
          className="mx-3 mt-2 flex-shrink-0 rounded-lg border border-rose-500/20 bg-rose-500/5 px-3 py-2 text-sm text-rose-600 dark:text-rose-400"
          role="alert"
        >
          {error}
        </div>
      )}

      <div
        ref={scrollRef}
        className="min-h-0 flex-1 overflow-y-auto px-1.5 py-1.5"
        aria-busy={busy}
        onScroll={(event) => {
          scrollTop.current = event.currentTarget.scrollTop;
        }}
      >
        {searchedQuery !== null && (
          <p role="status" className="px-1.5 pb-1 text-xs text-[var(--color-text-secondary)]">
            {busy
              ? t("searching")
              : [
                  searchedQuery
                    ? t("searchResultsFor", { query: searchedQuery })
                    : t("searchFilteredResults"),
                  hasMore
                    ? t("searchResultCountMore", { shown: results.length })
                    : t("searchResultCount", { count: results.length }),
                ].join(" · ")}
          </p>
        )}

        {ordered.length > 0 && (
          <ol ref={listRef} className="space-y-px" data-search-results>
            {ordered.map((ev, idx) => {
              const text = formatEventText(ev);
              const isChat = ev.kind === "chat.message";
              const insight = isChat ? getMessageInsight(ev.data) : "";
              const extras = formatEventExtras(ev);
              const evId = ev.id ? String(ev.id) : "";
              const senderId = String(ev.by || "").trim();
              const senderName = senderId ? getDisplayName(senderId) : "";
              const senderLabel = senderName || "—";
              const recipients = recipientsOf(ev).map(getDisplayName);
              const shownExtras = terms.length && matchesAny(extras.join(" "), terms) ? extras : [];
              // The sender perspective is searched too; say so when only it explains the hit.
              const insightHit =
                !!insight &&
                terms.length > 0 &&
                !matchesAny(text, terms) &&
                !shownExtras.length &&
                matchesAny(insight, terms);
              const canOpen = isChat && !!evId && !!onJumpToMessage;
              const hasActions = isChat && !!evId;
              const body = (
                <>
                  <span className="flex min-w-0 items-baseline gap-1.5 text-xs">
                    <span className="truncate font-semibold text-[var(--color-text-primary)]">
                      {senderLabel}
                    </span>
                    {ev.kind === "system.notify" ? (
                      <span className="shrink-0 text-[var(--color-text-tertiary)]">
                        {t("kindNotify")}
                      </span>
                    ) : recipients.length ? (
                      <span className="min-w-0 truncate text-[var(--color-text-tertiary)]">
                        → {recipients.join(", ")}
                      </span>
                    ) : null}
                    <span
                      className={classNames(
                        "ml-auto shrink-0 pl-2 font-mono text-[11px] text-[var(--color-text-muted)]",
                        // The row actions take this place; a long date must not show around them.
                        hasActions && "group-focus-within:invisible group-hover:invisible",
                      )}
                      title={formatFullTime(ev.ts)}
                    >
                      {formatTime(ev.ts, i18n?.language)}
                    </span>
                  </span>
                  <span
                    className="mt-0.5 line-clamp-2 break-words text-sm leading-snug text-[var(--color-text-primary)]"
                    data-search-snippet
                  >
                    {highlightText(snippetOf(text, terms), searchedQuery || "")}
                  </span>
                  {shownExtras.length ? (
                    <span
                      className="mt-0.5 block truncate text-xs text-[var(--color-text-tertiary)]"
                      data-search-extras
                    >
                      {highlightText(shownExtras.join("  ·  "), searchedQuery || "")}
                    </span>
                  ) : null}
                  {insightHit ? (
                    <span className="mt-0.5 line-clamp-1 text-xs text-[var(--color-text-tertiary)]">
                      {t("senderPerspective")}:{" "}
                      {highlightText(snippetOf(insight, terms), searchedQuery || "")}
                    </span>
                  ) : null}
                </>
              );
              const rowClass = "block w-full min-w-0 rounded-md px-2.5 py-2 text-left";
              return (
                <li
                  key={evId || `r${idx}`}
                  className="group relative rounded-md"
                  data-search-result={canOpen ? "open" : "static"}
                  data-current={currentId && currentId === evId ? "true" : undefined}
                >
                  {canOpen ? (
                    <button
                      type="button"
                      className={rowClass}
                      onClick={() => openResult(evId, true)}
                      onKeyDown={onRowKeyDown}
                      aria-label={`${t("openMessageContext")}: ${senderLabel}`}
                      data-search-row
                    >
                      {body}
                    </button>
                  ) : (
                    <div
                      className={rowClass}
                      tabIndex={-1}
                      onKeyDown={onRowKeyDown}
                      data-search-row
                    >
                      {body}
                    </div>
                  )}
                  {/* A phone opens the message and uses its own menu there; the room goes to text. */}
                  {hasActions ? (
                    // The actions take the time's place on the first line, so the snippet keeps the full width.
                    <span className="absolute right-1.5 top-1 hidden gap-0.5 bg-inherit group-focus-within:flex group-hover:flex">
                      <IconButton
                        label={senderName ? t("replyToSender", { name: senderName }) : t("reply")}
                        size="sm"
                        variant="ghost"
                        className="h-6 w-6"
                        onClick={() => {
                          onReply(ev);
                          // Back to the messages, where the reply is written.
                          onCollapsedChange?.(true);
                        }}
                      >
                        <ReplyIcon size={14} />
                      </IconButton>
                      <IconButton
                        label={t("copyLink")}
                        size="sm"
                        variant="ghost"
                        className="h-6 w-6"
                        onClick={() => copyLink(evId)}
                      >
                        <CopyIcon size={14} />
                      </IconButton>
                    </span>
                  ) : null}
                </li>
              );
            })}
          </ol>
        )}

        {hasMore && results.length > 0 && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="mt-1 w-full"
            onClick={() => void loadOlder()}
            disabled={busy}
          >
            {t("loadOlderResults")}
          </Button>
        )}

        {!busy && !error && results.length === 0 && (
          <div className="flex flex-col items-center gap-2 px-4 py-10 text-center">
            <SearchIcon size={22} className="text-[var(--color-text-tertiary)]" />
            <p className="text-sm text-[var(--color-text-secondary)]">
              {t(searchedQuery === null ? "searchStart" : "noResults")}
            </p>
            <p className="text-xs text-[var(--color-text-tertiary)]">
              {t(searchedQuery === null ? "searchStartHint" : "noResultsHint")}
            </p>
          </div>
        )}
      </div>
    </>
  );
}

type MessageSearchProps = SearchPanelProps & {
  top?: number;
  onResultsShownChange?: (shown: boolean) => void;
  /** With no filters row for the bar to lie over, as in a context, it takes its own line. */
  barInFlow?: boolean;
};

/**
 * Search as a mode of the message area: the filters row becomes the search row and the results
 * take the messages' place. Opening a result shows it in the messages with search kept as one
 * line that steps through the other results; closing search returns to the messages.
 */
export function MessageSearch(props: MessageSearchProps) {
  const authEpoch = useSyncExternalStore(onAuthChange, getSearchAuthEpoch);
  return <SearchView key={authEpoch} {...props} authEpoch={authEpoch} />;
}

function SearchView({
  authEpoch,
  top = 0,
  barInFlow = false,
  onResultsShownChange,
  ...props
}: MessageSearchProps & { authEpoch: number }) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  const { t } = useTranslation("chat");
  const [collapsed, setCollapsed] = useState(false);
  // The results cover the messages; the one-line bar does not.
  useChatObscuringView(!collapsed);
  useEffect(() => {
    if (!collapsed) inputRef.current?.focus({ preventScroll: true });
  }, [collapsed]);
  // The view lays out what the results cover, so it takes that out of the Tab order.
  useLayoutEffect(() => {
    onResultsShownChange?.(!collapsed);
  }, [collapsed, onResultsShownChange]);
  useLayoutEffect(() => () => onResultsShownChange?.(false), [onResultsShownChange]);
  return (
    <section
      className={classNames(
        // Above the members' row too: the results take the whole message view.
        "z-40 flex flex-col px-3 sm:px-4",
        collapsed && barInFlow ? "relative shrink-0" : "absolute inset-x-0",
        collapsed ? "border-b border-[var(--glass-border-subtle)]" : "bottom-0",
      )}
      style={{
        top: collapsed && barInFlow ? undefined : top,
        backgroundColor: "var(--color-bg-primary)",
        backgroundImage: "linear-gradient(var(--color-chat-bg), var(--color-chat-bg))",
      }}
      aria-label={t("searchMessages")}
      data-message-search={collapsed ? "bar" : "results"}
      onKeyDown={(event) => {
        if (event.key === "Escape" && collapsed) {
          event.preventDefault();
          props.onClose();
        }
      }}
    >
      <div className="chat-reading-width flex min-h-0 w-full flex-1 flex-col">
        <SearchBody
          {...props}
          authEpoch={authEpoch}
          inputRef={inputRef}
          collapsed={collapsed}
          onCollapsedChange={setCollapsed}
        />
      </div>
    </section>
  );
}
