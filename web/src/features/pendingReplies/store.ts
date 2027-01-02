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

/** What the user is writing, in the inbox, to the member who owns a step waiting for them. */
export type StepDraft = {
  text: string;
  files?: readonly File[];
  /** The recipient when the draft first held words or files: another one must be confirmed. */
  to?: string;
};

/** Who a step's reply goes to, with the name the page showed for them. */
export type StepRecipient = { id: string; name: string };

type StepAttempt = {
  clientId: string;
  /** A retry sends exactly this, under the same client id, to the same member. */
  text: string;
  files: readonly File[];
  to: StepRecipient;
  phase: "sending" | "uncertain";
};

export type StepEntry = { draft: StepDraft; attempt: StepAttempt | null; error: string | null };

export const EMPTY_STEP_ENTRY: StepEntry = { draft: { text: "" }, attempt: null, error: null };

export function stepKey(groupId: string, taskId: string): string {
  return JSON.stringify([groupId, taskId]);
}

/** Words or files in the box (Rust's trim uses Unicode White_Space, as this does). */
export function stepDraftHasContent(draft: StepDraft): boolean {
  return /\P{White_Space}/u.test(draft.text) || !!draft.files?.length;
}

/** A draft or a send not yet confirmed: the step must not be marked done past it. */
export function stepReplyHeld(entry: StepEntry | undefined): boolean {
  return !!entry && (!!entry.attempt || stepDraftHasContent(entry.draft));
}

export function hasUnsentStepDraft(steps: Record<string, StepEntry>): boolean {
  return Object.values(steps).some(stepReplyHeld);
}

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
  steps: Record<string, StepEntry>;
  setStepDraft: (key: string, draft: StepDraft) => void;
  /** Starts sending the draft to `to`, or again exactly what an unconfirmed send carried. */
  beginStep: (key: string, to: StepRecipient, newId: () => string) => StepAttempt | null;
  failStep: (key: string, clientId: string, error: string, uncertain: boolean) => void;
  /** The message is on the ledger: the draft is done with. */
  completeStep: (key: string, clientId: string) => void;
  /**
   * Drops drafts for steps a fresh list of their Group no longer holds: the row that showed
   * them is gone, and an unseen draft must not hold the page. A send on its way stays.
   */
  retainSteps: (listedGroups: readonly string[], listed: readonly string[]) => void;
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
    steps: {},
    setStepDraft: (key, draft) =>
      set((state) => {
        const current = state.steps[key] ?? EMPTY_STEP_ENTRY;
        // While a send is out or unconfirmed, what it carries stays as it was.
        if (current.attempt) return state;
        return { steps: { ...state.steps, [key]: { ...current, draft, error: null } } };
      }),
    beginStep: (key, to, newId) => {
      const current = get().steps[key] ?? EMPTY_STEP_ENTRY;
      if (current.attempt?.phase === "sending") return null;
      const attempt: StepAttempt = current.attempt
        ? { ...current.attempt, phase: "sending" }
        : {
            clientId: newId(),
            text: current.draft.text,
            files: current.draft.files ?? [],
            to,
            phase: "sending",
          };
      set((state) => ({ steps: { ...state.steps, [key]: { ...current, attempt, error: null } } }));
      return attempt;
    },
    failStep: (key, clientId, error, uncertain) =>
      set((state) => {
        const current = state.steps[key];
        if (current?.attempt?.clientId !== clientId) return state;
        return {
          steps: {
            ...state.steps,
            [key]: {
              ...current,
              attempt: uncertain ? { ...current.attempt, phase: "uncertain" } : null,
              error,
            },
          },
        };
      }),
    completeStep: (key, clientId) =>
      set((state) => {
        if (state.steps[key]?.attempt?.clientId !== clientId) return state;
        const steps = { ...state.steps };
        delete steps[key];
        return { steps };
      }),
    retainSteps: (listedGroups, listed) =>
      set((state) => {
        const groups = new Set(listedGroups);
        const keep = new Set(listed);
        let steps: Record<string, StepEntry> | undefined;
        for (const [key, entry] of Object.entries(state.steps)) {
          if (keep.has(key) || entry.attempt?.phase === "sending") continue;
          let groupId: unknown;
          try {
            groupId = (JSON.parse(key) as unknown[])[0];
          } catch {
            groupId = undefined;
          }
          if (typeof groupId !== "string" || !groups.has(groupId)) continue;
          steps ??= { ...state.steps };
          delete steps[key];
        }
        return steps ? { steps } : state;
      }),
    retainGroups: (groupIds) =>
      set((state) => {
        const allowed = new Set(groupIds);
        const kept = <T>(table: Record<string, T>) =>
          Object.fromEntries(
            Object.entries(table).filter(([key]) => {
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
        const entries = kept(state.entries);
        const steps = kept(state.steps);
        return Object.keys(entries).length === Object.keys(state.entries).length &&
          Object.keys(steps).length === Object.keys(state.steps).length
          ? state
          : { entries, steps };
      }),
    clearAll: () => set({ entries: {}, steps: {} }),
  }));
}
