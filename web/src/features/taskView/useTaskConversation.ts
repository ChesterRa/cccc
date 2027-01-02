import { useCallback, useEffect, useRef, useState } from "react";
import { shouldShowInConversation } from "../../hooks/chat/chatTabBasics";
import { searchChatMessages } from "../../services/api";
import type { LedgerEvent } from "../../types";
import { isFormalChatMessageEvent } from "../../utils/chatSend";

const PAGE_SIZE = 200;
/** A task named in more messages than this shows its most recent ones, and says so. */
export const MAX_TASK_SEARCH_PAGES = 10;

const NO_MEMBERS: ReadonlySet<string> = new Set();

type State = {
  key: string;
  events: LedgerEvent[];
  /** Membership confirmed by the daemon, including instructions without a task number. */
  serverMemberIds: ReadonlySet<string>;
  loaded: boolean;
  loading: boolean;
  error: boolean;
  truncated: boolean;
};

function empty(key: string): State {
  return {
    key,
    events: [],
    serverMemberIds: NO_MEMBERS,
    loaded: false,
    loading: false,
    error: false,
    truncated: false,
  };
}

/**
 * The task's messages, current instructions and replies, newest page first.
 * Only a page marked include_task_replies confirms membership for messages
 * without a task reference or number. Judge unmarked pages locally.
 */
export function useTaskConversation(groupId: string, taskId: string, instructionKey = "") {
  // An open step can get a new thread without changing its task ID.
  const key = groupId && taskId ? JSON.stringify([groupId, taskId, instructionKey]) : "";
  const [state, setState] = useState<State>(() => empty(key));
  const visit = useRef<AbortController | null>(null);

  const load = useCallback(() => {
    if (!key) return;
    visit.current?.abort();
    const request = new AbortController();
    visit.current = request;
    setState((current) => ({
      ...(current.key === key ? current : empty(key)),
      loading: true,
      error: false,
    }));
    void (async () => {
      const pages: { events: LedgerEvent[]; marked: boolean }[] = [];
      let before = "";
      let truncated = false;
      for (let page = 0; ; page += 1) {
        if (page >= MAX_TASK_SEARCH_PAGES) {
          truncated = true;
          break;
        }
        const response = await searchChatMessages(
          groupId,
          "",
          { taskId, includeTaskReplies: true, limit: PAGE_SIZE, before: before || undefined },
          { signal: request.signal },
        );
        if (request.signal.aborted) return;
        if (!response.ok) {
          setState((current) => ({ ...current, loading: false, error: true }));
          return;
        }
        const events = response.result.events ?? [];
        pages.unshift({ events, marked: response.result.include_task_replies === true });
        const oldest = String(events[0]?.id || "");
        if (!response.result.has_more || !oldest) break;
        before = oldest;
      }
      const events: LedgerEvent[] = [];
      const serverMemberIds = new Set<string>();
      for (const page of pages) {
        for (const event of page.events) {
          if (!isFormalChatMessageEvent(event) || !shouldShowInConversation(event)) continue;
          events.push(event);
          const id = String(event.id || "").trim();
          if (page.marked && id) serverMemberIds.add(id);
        }
      }
      setState({
        key,
        events,
        serverMemberIds,
        loaded: true,
        loading: false,
        error: false,
        truncated,
      });
    })();
  }, [groupId, key, taskId]);

  useEffect(() => {
    if (!key) {
      setState(empty(""));
      return;
    }
    load();
    return () => visit.current?.abort();
  }, [key, load]);

  const current = state.key === key ? state : empty(key);
  return {
    active: !!key,
    events: current.events,
    serverMemberIds: current.serverMemberIds,
    loaded: current.loaded,
    loading: current.loading || (!!key && !current.loaded && !current.error),
    error: current.error,
    truncated: current.truncated,
    refresh: load,
  };
}
