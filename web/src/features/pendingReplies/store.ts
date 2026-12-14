import { createContext, useContext, useEffect } from "react";
import { createStore, type StoreApi } from "zustand/vanilla";
import type { PendingReplyAnswer } from "../../services/api/pendingReplies";
import type { LedgerEvent } from "../../types";
import type { LivePendingStatus } from "./liveStatusContext";
import { CHET_PRINCIPAL } from "../../utils/chetIdentity";
import { pendingReplyView, withLiveReplyStatus } from "./model";
import type { ReplyDraft, StructuredQuestion } from "./types";

type Attempt = {
  clientId: string;
  answer: PendingReplyAnswer;
  /** Sent with the answer; a retry sends the same files under the same client id. */
  files: readonly File[];
  question: StructuredQuestion | null;
  phase: "sending" | "uncertain";
};

export type ReplyEntry = {
  draft: ReplyDraft;
  attempt: Attempt | null;
  error: string | null;
  closed: "answered" | "withdrawn" | null;
  cancelReason?: string;
  closingToken?: string | null;
  closeError?: string | null;
  confirmed: boolean;
  /** A server-confirmed outcome allows a reload. Keep the retained draft for display. */
  resolvedElsewhere?: boolean;
};

export const EMPTY_REPLY_ENTRY: ReplyEntry = {
  draft: { selection: null, text: "" },
  attempt: null,
  error: null,
  closed: null,
  confirmed: false,
};

type PendingReplyStore = {
  entries: Record<string, ReplyEntry>;
  setDraft: (key: string, draft: ReplyDraft) => void;
  setError: (key: string, error: string) => void;
  begin: (
    key: string,
    answer: PendingReplyAnswer,
    files: readonly File[],
    newId: () => string,
    question?: StructuredQuestion | null,
  ) => Attempt | null;
  fail: (key: string, clientId: string, error: string, uncertain: boolean) => void;
  complete: (key: string, clientId: string) => void;
  close: (key: string, clientId: string, state: "answered" | "withdrawn") => void;
  beginClose: (key: string) => string | null;
  completeClose: (key: string, token: string, cancelReason?: string) => void;
  failClose: (key: string, token: string, error: string) => void;
  clear: (key: string) => void;
  retainGroups: (groupIds: readonly string[]) => void;
  clearAll: () => void;
};

export type PendingReplyStoreApi = StoreApi<PendingReplyStore>;
export const PendingReplyStoreContext = createContext<PendingReplyStoreApi | null>(null);

export function replyKey(groupId: string, eventId: string): string {
  return JSON.stringify([groupId, eventId]);
}

export function hasUnsentReplyDraft(entries: Record<string, ReplyEntry>): boolean {
  return Object.values(entries).some(
    ({ attempt, closed, draft, resolvedElsewhere }) =>
      !closed &&
      !resolvedElsewhere &&
      Boolean(
        attempt ||
        draft.selection?.kind === "option" ||
        /\P{White_Space}/u.test(draft.text) ||
        /\P{White_Space}/u.test(draft.note ?? "") ||
        draft.files?.length,
      ),
  );
}

/** The inbox filters out closed requests and the timeline virtualizes them.
 * Observe their individual outcomes before either view drops the row. */
export function useResolvedReplyDrafts(
  groupId: string,
  events: readonly LedgerEvent[],
  live?: Record<string, LivePendingStatus>,
) {
  const store = useContext(PendingReplyStoreContext);
  useEffect(() => {
    if (!store || !groupId) return;
    const { entries } = store.getState();
    if (!hasUnsentReplyDraft(entries)) return;
    let changed: Record<string, ReplyEntry> | undefined;
    for (const event of events) {
      if (!event.id || (event.group_id && event.group_id !== groupId)) continue;
      const status = live?.[event.id]?.status;
      if (!event._obligation_status?.user && !status?.obligation_status?.user) continue;
      const key = replyKey(groupId, event.id);
      const entry = entries[key];
      if (!entry || entry.closed || entry.resolvedElsewhere) continue;
      const merged = withLiveReplyStatus(event, status);
      const state = pendingReplyView(merged)?.state;
      if (state !== "answered" && state !== "withdrawn") continue;
      // An answer can precede its matching receipt. The same client ID and files
      // are still needed to retry, unless Chet already answered for the user.
      if (
        entry.attempt &&
        !(state === "answered" && merged._user_request?.reply_by === CHET_PRINCIPAL)
      )
        continue;
      changed ??= { ...entries };
      changed[key] = { ...entry, resolvedElsewhere: true };
    }
    if (changed) store.setState({ entries: changed });
  }, [store, groupId, events, live]);
}

/** In-memory only: drafts and retry identity survive virtual-row unmounts. */
export function createPendingReplyStore(): PendingReplyStoreApi {
  let closeSeq = 0;
  return createStore<PendingReplyStore>((set, get) => ({
    entries: {},
    setDraft: (key, draft) =>
      set((state) => {
        const current = state.entries[key] ?? EMPTY_REPLY_ENTRY;
        if (current.attempt || current.closed || current.closingToken) return state;
        return {
          entries: {
            ...state.entries,
            [key]: { ...current, draft, error: null, resolvedElsewhere: false },
          },
        };
      }),
    setError: (key, error) =>
      set((state) => {
        const current = state.entries[key] ?? EMPTY_REPLY_ENTRY;
        if (current.attempt || current.closed || current.closingToken) return state;
        return { entries: { ...state.entries, [key]: { ...current, error } } };
      }),
    begin: (key, answer, files, newId, question) => {
      const current = get().entries[key] ?? EMPTY_REPLY_ENTRY;
      if (current.closed || current.closingToken) return null;
      if (current.attempt?.phase === "sending") return null;
      if (
        current.attempt &&
        (JSON.stringify(current.attempt.answer) !== JSON.stringify(answer) ||
          current.attempt.files.length !== files.length ||
          current.attempt.files.some((file, index) => file !== files[index]))
      )
        return null;
      const attempt: Attempt = current.attempt
        ? { ...current.attempt, phase: "sending" }
        : { clientId: newId(), answer, files, question: question ?? null, phase: "sending" };
      set((state) => ({
        entries: {
          ...state.entries,
          [key]: { ...current, attempt, error: null, resolvedElsewhere: false },
        },
      }));
      return attempt;
    },
    fail: (key, clientId, error, uncertain) =>
      set((state) => {
        const current = state.entries[key];
        if (current?.attempt?.clientId !== clientId) return state;
        return {
          entries: {
            ...state.entries,
            [key]: {
              ...current,
              attempt: uncertain ? { ...current.attempt, phase: "uncertain" } : null,
              error,
            },
          },
        };
      }),
    complete: (key, clientId) =>
      set((state) => {
        const current = state.entries[key];
        if (current?.attempt?.clientId !== clientId) return state;
        return {
          entries: {
            ...state.entries,
            // The answer holds its files now; a pasted picture need not stay in memory.
            [key]: {
              ...current,
              draft: { ...current.draft, files: undefined },
              attempt: null,
              error: null,
              closed: "answered",
              confirmed: true,
            },
          },
        };
      }),
    close: (key, clientId, closed) =>
      set((state) => {
        const current = state.entries[key];
        if (current?.attempt?.clientId !== clientId) return state;
        return {
          entries: {
            ...state.entries,
            [key]: {
              ...current,
              attempt: null,
              error: null,
              closed,
              cancelReason: undefined,
              confirmed: false,
            },
          },
        };
      }),
    beginClose: (key) => {
      const current = get().entries[key] ?? EMPTY_REPLY_ENTRY;
      if (current.attempt || current.closed || current.closingToken) return null;
      const token = `close:${++closeSeq}`;
      set((state) => ({
        entries: { ...state.entries, [key]: { ...current, closingToken: token, closeError: null } },
      }));
      return token;
    },
    completeClose: (key, token, cancelReason) =>
      set((state) => {
        const current = state.entries[key];
        if (!current || current.closingToken !== token) return state;
        return {
          entries: {
            ...state.entries,
            [key]: {
              ...current,
              attempt: null,
              error: null,
              closingToken: null,
              closeError: null,
              closed: "withdrawn",
              cancelReason,
              confirmed: false,
            },
          },
        };
      }),
    failClose: (key, token, error) =>
      set((state) => {
        const current = state.entries[key];
        if (!current || current.closingToken !== token) return state;
        return {
          entries: {
            ...state.entries,
            [key]: { ...current, closingToken: null, closeError: error },
          },
        };
      }),
    clear: (key) =>
      set((state) => {
        if (!state.entries[key] || state.entries[key].attempt || state.entries[key].closingToken)
          return state;
        const entries = { ...state.entries };
        delete entries[key];
        return { entries };
      }),
    retainGroups: (groupIds) =>
      set((state) => {
        const allowed = new Set(groupIds);
        const entries = Object.fromEntries(
          Object.entries(state.entries).filter(([key]) => {
            try {
              const parsed: unknown = JSON.parse(key);
              return (
                Array.isArray(parsed) && typeof parsed[0] === "string" && allowed.has(parsed[0])
              );
            } catch {
              return false;
            }
          }),
        );
        return Object.keys(entries).length === Object.keys(state.entries).length
          ? state
          : { entries };
      }),
    clearAll: () => set({ entries: {} }),
  }));
}
