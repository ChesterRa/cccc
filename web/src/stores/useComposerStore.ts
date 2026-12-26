// Chat composer state store with per-group draft preservation.
import { create } from "zustand";
import type {
  ComposerGroupMentionToken,
  ComposerAgentMentionToken,
} from "../hooks/composerGroupMentions";
import type {
  AssistantVoiceDocument,
  PresentationMessageRef,
  ReplyTarget,
  VoiceDocumentMessageRef,
} from "../types";
import { appendUniqueFiles } from "../utils/clipboardFiles";
import { voiceDocumentRefMatchesDocument } from "../utils/voiceDocumentRefs";
import {
  loadComposerMessageModePreference,
  normalizeComposerMessageMode,
  normalizeReplyMessageMode,
  saveComposerMessageModePreference,
  type ComposerMessageMode,
} from "./composerMessageMode";

export {
  COMPOSER_MESSAGE_MODE_STORAGE_KEY,
  DEFAULT_COMPOSER_MESSAGE_MODE,
  loadComposerMessageModePreference,
  normalizeComposerMessageMode,
  normalizeReplyMessageMode,
  type ComposerMessageMode,
} from "./composerMessageMode";
export {
  getComposerDestGroupDisplayValue,
  getEffectiveComposerDestGroupId,
  isComposerGroupSettled,
} from "./composerGroupRouting";

const initialMessageMode = loadComposerMessageModePreference();

function isLocalDestination(state: { activeGroupId: string; destGroupId: string }): boolean {
  return !state.destGroupId || state.destGroupId === state.activeGroupId;
}

/** The composer fields that show `draft` (or an empty composer) for `groupId`. */
function composerFieldsForDraft(
  state: Pick<ComposerState, "normalToTextByGroup" | "preferredMessageMode">,
  groupId: string,
  draft: GroupDraft | null | undefined,
) {
  return {
    composerGroupMentionTokens: draft?.composerGroupMentionTokens || [],
    composerAgentMentionTokens: draft?.composerAgentMentionTokens || [],
    composerText: draft?.composerText || "",
    taskPrefillId: "",
    composerFiles: draft?.composerFiles || [],
    toText: draft?.toText ?? state.normalToTextByGroup[groupId] ?? "",
    replyTarget: draft?.replyTarget || null,
    quotedPresentationRef: draft?.quotedPresentationRef || null,
    quotedVoiceDocumentRef: draft?.quotedVoiceDocumentRef || null,
    messageMode: draft?.replyTarget
      ? normalizeReplyMessageMode(draft.messageMode)
      : draft?.messageMode || state.preferredMessageMode,
    // A draft retains its explicit destination and recipients across Group switches.
    destGroupId: draft?.destGroupId || groupId,
    retryCandidate: draft?.retryCandidate || null,
  };
}

export interface GroupDraft {
  /** Explicit delivery destination, which may differ from the draft's owning Group. */
  destGroupId?: string;
  retryCandidate?: RetryCandidate | null;
  composerGroupMentionTokens?: ComposerGroupMentionToken[];
  composerAgentMentionTokens?: ComposerAgentMentionToken[];
  composerText: string;
  composerFiles: File[];
  toText: string;
  replyTarget: ReplyTarget;
  quotedPresentationRef: PresentationMessageRef | null;
  quotedVoiceDocumentRef: VoiceDocumentMessageRef | null;
  messageMode: ComposerMessageMode;
}

/** A complete, page-local send snapshot. Files remain in memory, like ordinary drafts. */
export interface FailedSend extends GroupDraft {
  id: string;
  /** A local send whose HTTP result is unknown can still appear on the ledger. */
  uncertain?: boolean;
  originGroupId: string;
  destGroupId: string;
  /** The task that supplied the entire text, if it was sent with an untouched prefix. */
  taskPrefillId?: string;
  /** An unchanged restored request may reuse its original ID when this key still matches. */
  retryKey: string | null;
  /** The composer's personEpoch when the send started. */
  personEpoch?: number;
}

interface RetryCandidate {
  unconfirmedDraft?: GroupDraft;
  id: string;
  originGroupId: string;
  retryKey: string;
  text: string;
  files: File[];
}

export interface ComposerState {
  composerGroupMentionTokens: ComposerGroupMentionToken[];
  composerAgentMentionTokens: ComposerAgentMentionToken[];
  setComposerGroupMentionTokens: (
    tokens:
      | ComposerGroupMentionToken[]
      | ((prev: ComposerGroupMentionToken[]) => ComposerGroupMentionToken[]),
  ) => void;
  setComposerAgentMentionTokens: (
    tokens:
      | ComposerAgentMentionToken[]
      | ((prev: ComposerAgentMentionToken[]) => ComposerAgentMentionToken[]),
  ) => void;
  activeGroupId: string;
  preferredMessageMode: ComposerMessageMode;
  // Current active state
  composerText: string;
  taskPrefillId: string;
  composerFiles: File[];
  toText: string;
  replyTarget: ReplyTarget;
  quotedPresentationRef: PresentationMessageRef | null;
  quotedVoiceDocumentRef: VoiceDocumentMessageRef | null;
  messageMode: ComposerMessageMode;
  destGroupId: string;

  /** Changes when another credential takes the page; a send started before belongs to the previous person. */
  personEpoch: number;
  // Drafts per group (memory only)
  drafts: Record<string, GroupDraft>;
  normalToTextByGroup: Record<string, string>;
  failedSendsByGroup: Record<string, FailedSend[]>;
  retryCandidate: RetryCandidate | null;

  // Actions
  setComposerText: (text: string | ((prev: string) => string)) => void;
  setTaskPrefill: (taskId: string, text: string) => void;
  setComposerFiles: (files: File[]) => void;
  appendComposerFiles: (files: File[]) => void;
  setToText: (text: string) => void;
  setReplyToText: (text: string) => void;
  setReplyTarget: (target: ReplyTarget) => void;
  setQuotedPresentationRef: (ref: PresentationMessageRef | null) => void;
  setQuotedVoiceDocumentRef: (ref: VoiceDocumentMessageRef | null) => void;
  clearQuotedVoiceDocumentRefsForDocument: (
    groupId: string,
    document: AssistantVoiceDocument,
  ) => void;
  setMessageMode: (mode: ComposerMessageMode) => void;
  setDestGroupId: (groupId: string) => void;
  clearComposer: () => void;

  // Group switching: save current draft and load new group's draft
  switchGroup: (fromGroupId: string | null, toGroupId: string | null) => void;
  /** Put drafts kept across a reload back, into empty places only. */
  restoreDrafts: (drafts: Record<string, GroupDraft>) => void;
  /** Another credential took over this page: drop the previous person's unsent work. */
  forgetPersonDrafts: () => void;
  upsertDraft: (groupId: string, updater: (draft: GroupDraft | null) => GroupDraft | null) => void;
  // Clear draft for a specific group
  clearDraft: (groupId: string) => void;
  enqueueFailedSend: (snapshot: FailedSend) => void;
  restoreFailedSend: (groupId: string, id: string) => boolean;
  discardFailedSend: (groupId: string, id: string) => void;
}

/** A recovery must not replace even an unfinished or whitespace-only draft. */
export function hasComposerDraft(
  state: Pick<
    ComposerState,
    | "composerText"
    | "composerFiles"
    | "replyTarget"
    | "quotedPresentationRef"
    | "quotedVoiceDocumentRef"
  >,
): boolean {
  return !!(
    state.composerText.length ||
    state.composerFiles.length ||
    state.replyTarget ||
    state.quotedPresentationRef ||
    state.quotedVoiceDocumentRef
  );
}

/**
 * Like hasComposerDraft, but an untouched task prefix is not the user's draft: the store clears
 * `taskPrefillId` on any text edit, so while it is set the text is the prefix alone. Restoring a
 * failed send may replace that prefix.
 */
export function hasUserComposerDraft(
  state: Parameters<typeof hasComposerDraft>[0] & Pick<ComposerState, "taskPrefillId">,
): boolean {
  return hasComposerDraft(state.taskPrefillId ? { ...state, composerText: "" } : state);
}

export const useComposerStore = create<ComposerState>((set, get) => ({
  composerGroupMentionTokens: [],
  composerAgentMentionTokens: [],
  setComposerGroupMentionTokens: (tokens) =>
    set((s) => ({
      composerGroupMentionTokens:
        typeof tokens === "function" ? tokens(s.composerGroupMentionTokens) : tokens,
    })),
  setComposerAgentMentionTokens: (tokens) =>
    set((s) => ({
      composerAgentMentionTokens:
        typeof tokens === "function" ? tokens(s.composerAgentMentionTokens) : tokens,
    })),
  activeGroupId: "",
  preferredMessageMode: initialMessageMode,
  composerText: "",
  taskPrefillId: "",
  composerFiles: [],
  toText: "",
  replyTarget: null,
  quotedPresentationRef: null,
  quotedVoiceDocumentRef: null,
  messageMode: initialMessageMode,
  destGroupId: "",
  personEpoch: 0,
  drafts: {},
  normalToTextByGroup: {},
  failedSendsByGroup: {},
  retryCandidate: null,

  setComposerText: (text) =>
    set((state) => {
      const next = typeof text === "function" ? text(state.composerText) : text;
      return {
        composerText: next,
        taskPrefillId: next === state.composerText ? state.taskPrefillId : "",
        retryCandidate: next === state.composerText ? state.retryCandidate : null,
      };
    }),
  setTaskPrefill: (taskId, text) =>
    set({ composerText: text, taskPrefillId: taskId, retryCandidate: null }),
  setComposerFiles: (files) =>
    set((state) => ({
      composerFiles: files,
      retryCandidate: files === state.composerFiles ? state.retryCandidate : null,
    })),

  appendComposerFiles: (files) =>
    set((state) => {
      const next = appendUniqueFiles(state.composerFiles, files);
      return {
        composerFiles: next,
        retryCandidate: next.length === state.composerFiles.length ? state.retryCandidate : null,
      };
    }),

  setToText: (text) =>
    set((state) => {
      const nextText = String(text || "");
      if (state.replyTarget || !state.activeGroupId || !isLocalDestination(state)) {
        return { toText: nextText };
      }
      return {
        toText: nextText,
        normalToTextByGroup: { ...state.normalToTextByGroup, [state.activeGroupId]: nextText },
      };
    }),
  setReplyToText: (text) =>
    set((state) => {
      const activeGroupId = String(state.activeGroupId || "").trim();
      const normalToTextByGroup =
        activeGroupId &&
        !state.replyTarget &&
        isLocalDestination(state) &&
        state.normalToTextByGroup[activeGroupId] === undefined
          ? { ...state.normalToTextByGroup, [activeGroupId]: state.toText }
          : state.normalToTextByGroup;
      return { toText: String(text || ""), normalToTextByGroup };
    }),
  setReplyTarget: (target) =>
    set((state) => {
      if (target) {
        return { replyTarget: target, messageMode: "send" };
      }
      const activeGroupId = String(state.activeGroupId || "").trim();
      const normalToText = activeGroupId ? state.normalToTextByGroup[activeGroupId] : undefined;
      return {
        replyTarget: null,
        toText: normalToText ?? "",
        // Reply destinations are temporary, including cross-group replies.
        ...(state.replyTarget ? { destGroupId: activeGroupId } : {}),
        messageMode: state.preferredMessageMode,
      };
    }),
  setQuotedPresentationRef: (ref) => set({ quotedPresentationRef: ref }),
  setQuotedVoiceDocumentRef: (ref) => set({ quotedVoiceDocumentRef: ref }),
  clearQuotedVoiceDocumentRefsForDocument: (groupId, document) =>
    set((state) => {
      const gid = String(groupId || "").trim();
      if (!gid) return state;
      const activeMatches =
        String(state.activeGroupId || "").trim() === gid &&
        !!state.quotedVoiceDocumentRef &&
        voiceDocumentRefMatchesDocument(state.quotedVoiceDocumentRef, gid, document);
      const draft = state.drafts[gid];
      const draftMatches =
        !!draft?.quotedVoiceDocumentRef &&
        voiceDocumentRefMatchesDocument(draft.quotedVoiceDocumentRef, gid, document);
      if (!activeMatches && !draftMatches) return state;
      return {
        ...(activeMatches ? { quotedVoiceDocumentRef: null } : {}),
        ...(draftMatches
          ? { drafts: { ...state.drafts, [gid]: { ...draft, quotedVoiceDocumentRef: null } } }
          : {}),
      };
    }),
  setMessageMode: (mode) => {
    if (get().replyTarget) {
      set({ messageMode: normalizeReplyMessageMode(mode) });
      return;
    }
    const normalized = normalizeComposerMessageMode(mode);
    saveComposerMessageModePreference(normalized);
    set({ preferredMessageMode: normalized, messageMode: normalized });
  },
  setDestGroupId: (groupId) =>
    set((state) => {
      const destGroupId = String(groupId || "").trim() || state.activeGroupId;
      if (destGroupId === (state.destGroupId || state.activeGroupId)) return { destGroupId };
      return {
        destGroupId,
        // Actor IDs are scoped to a Group. A temporary remote selection must
        // neither inherit nor replace this Group's normal recipients.
        ...(!state.replyTarget
          ? {
              toText:
                destGroupId === state.activeGroupId
                  ? (state.normalToTextByGroup[state.activeGroupId] ?? "")
                  : "",
            }
          : {}),
      };
    }),

  clearComposer: () =>
    set((state) => {
      const activeGroupId = String(state.activeGroupId || "").trim();
      const normalToText =
        state.normalToTextByGroup[activeGroupId] ??
        (state.replyTarget || !isLocalDestination(state) ? "" : state.toText);
      return {
        composerGroupMentionTokens: [],
        composerAgentMentionTokens: [],
        composerText: "",
        taskPrefillId: "",
        composerFiles: [],
        toText: normalToText,
        replyTarget: null,
        quotedPresentationRef: null,
        quotedVoiceDocumentRef: null,
        messageMode: state.preferredMessageMode,
        destGroupId: activeGroupId,
        retryCandidate: null,
      };
    }),

  switchGroup: (fromGroupId, toGroupId) => {
    const state = get();
    const normalizedFromGroupId = String(fromGroupId || "").trim();
    const normalizedToGroupId = String(toGroupId || "").trim();
    if (String(state.activeGroupId || "").trim() === normalizedToGroupId) {
      return;
    }
    const newDrafts = { ...state.drafts };

    // Save current state as draft for the old group (if any content)
    if (normalizedFromGroupId) {
      // A task view ends when leaving its Group. Only the user's draft goes with it.
      const composerText = state.taskPrefillId ? "" : state.composerText;
      const hasContent =
        composerText.length > 0 ||
        state.composerFiles.length > 0 ||
        state.replyTarget ||
        state.quotedPresentationRef ||
        state.quotedVoiceDocumentRef;

      if (hasContent) {
        newDrafts[normalizedFromGroupId] = {
          composerGroupMentionTokens: state.composerGroupMentionTokens,
          composerAgentMentionTokens: state.composerAgentMentionTokens,
          composerText,
          composerFiles: state.composerFiles,
          toText: state.toText,
          destGroupId: state.destGroupId || normalizedFromGroupId,
          retryCandidate: state.taskPrefillId ? null : state.retryCandidate,
          replyTarget: state.replyTarget,
          quotedPresentationRef: state.quotedPresentationRef,
          quotedVoiceDocumentRef: state.quotedVoiceDocumentRef,
          messageMode: state.messageMode,
        };
      } else {
        delete newDrafts[normalizedFromGroupId];
      }
    }

    // Load draft for the new group
    const draft = normalizedToGroupId ? newDrafts[normalizedToGroupId] : null;
    set({
      activeGroupId: normalizedToGroupId,
      drafts: newDrafts,
      ...composerFieldsForDraft(state, normalizedToGroupId, draft),
    });
  },

  restoreDrafts: (restored) =>
    set((state) => {
      const activeGroupId = String(state.activeGroupId || "").trim();
      const drafts = { ...state.drafts };
      let active: ReturnType<typeof composerFieldsForDraft> | null = null;
      let changed = false;
      for (const [groupId, draft] of Object.entries(restored)) {
        if (groupId === activeGroupId) {
          // Never undo what the user did since the page loaded: text, attachments, a reply,
          // recipients, send mode or destination. Choosing recipients or a mode also moves the
          // remembered defaults, so compare with the page-load route instead. An untouched task
          // prefix gives way, as it does to any user draft.
          const untouched =
            !hasUserComposerDraft(state) &&
            state.toText === "" &&
            state.messageMode === initialMessageMode &&
            isLocalDestination(state);
          if (untouched) {
            active = composerFieldsForDraft(state, groupId, draft);
            changed = true;
          }
        } else if (groupId && !drafts[groupId]) {
          drafts[groupId] = draft;
          changed = true;
        }
      }
      return changed ? { drafts, ...(active ?? {}) } : state;
    }),

  forgetPersonDrafts: () =>
    set((state) => ({
      personEpoch: state.personEpoch + 1,
      ...composerFieldsForDraft(
        { ...state, normalToTextByGroup: {} },
        String(state.activeGroupId || "").trim(),
        null,
      ),
      drafts: {},
      normalToTextByGroup: {},
      failedSendsByGroup: {},
    })),

  upsertDraft: (groupId, updater) =>
    set((state) => {
      const gid = String(groupId || "").trim();
      if (!gid) return state;
      const previous = state.drafts[gid] || null;
      let nextDraft = updater(previous);
      if (
        nextDraft?.retryCandidate &&
        previous &&
        (nextDraft.composerText !== previous.composerText ||
          nextDraft.composerFiles.length !== previous.composerFiles.length ||
          nextDraft.composerFiles.some((file, index) => file !== previous.composerFiles[index]))
      ) {
        nextDraft = { ...nextDraft, retryCandidate: null };
      }
      const drafts = { ...state.drafts };
      if (nextDraft) {
        drafts[gid] = nextDraft;
      } else {
        delete drafts[gid];
      }
      return { drafts };
    }),

  clearDraft: (groupId) => {
    const state = get();
    const newDrafts = { ...state.drafts };
    delete newDrafts[groupId];
    set({ drafts: newDrafts });
  },

  enqueueFailedSend: (snapshot) =>
    set((state) => {
      const queue = state.failedSendsByGroup[snapshot.originGroupId] || [];
      const index = queue.findIndex((item) => item.id === snapshot.id);
      const next = queue.slice();
      if (index < 0) next.push(snapshot);
      else next[index] = snapshot;
      return {
        failedSendsByGroup: { ...state.failedSendsByGroup, [snapshot.originGroupId]: next },
      };
    }),

  restoreFailedSend: (groupId, id) => {
    const state = get();
    if (state.activeGroupId !== groupId || hasUserComposerDraft(state)) return false;
    const queue = state.failedSendsByGroup[groupId] || [];
    const snapshot = queue.find((item) => item.id === id);
    if (!snapshot) return false;
    const remaining = queue.filter((item) => item.id !== id);
    const failedSendsByGroup = { ...state.failedSendsByGroup };
    if (remaining.length) failedSendsByGroup[groupId] = remaining;
    else delete failedSendsByGroup[groupId];
    set({
      composerGroupMentionTokens: snapshot.composerGroupMentionTokens || [],
      composerAgentMentionTokens: snapshot.composerAgentMentionTokens || [],
      composerText: snapshot.composerText,
      taskPrefillId: snapshot.taskPrefillId || "",
      composerFiles: snapshot.composerFiles,
      toText: snapshot.toText,
      replyTarget: snapshot.replyTarget,
      quotedPresentationRef: snapshot.quotedPresentationRef,
      quotedVoiceDocumentRef: snapshot.quotedVoiceDocumentRef,
      messageMode: snapshot.messageMode,
      destGroupId: snapshot.destGroupId,
      retryCandidate: snapshot.retryKey
        ? {
            unconfirmedDraft: snapshot.uncertain ? snapshot : undefined,
            id: snapshot.id,
            originGroupId: snapshot.originGroupId,
            retryKey: snapshot.retryKey,
            text: snapshot.composerText,
            files: snapshot.composerFiles,
          }
        : null,
      failedSendsByGroup,
    });
    return true;
  },

  discardFailedSend: (groupId, id) =>
    set((state) => {
      const queue = state.failedSendsByGroup[groupId] || [];
      const remaining = queue.filter((item) => item.id !== id);
      if (queue.length === remaining.length) return state;
      const failedSendsByGroup = { ...state.failedSendsByGroup };
      if (remaining.length) failedSendsByGroup[groupId] = remaining;
      else delete failedSendsByGroup[groupId];
      return { failedSendsByGroup };
    }),
}));

/** The restored message can be in the composer, another Group's draft or the failed queue. */
export function confirmComposerSend(groupId: string, clientId: string): void {
  const state = useComposerStore.getState();
  if (state.failedSendsByGroup[groupId]?.some((item) => item.id === clientId && item.uncertain)) {
    state.discardFailedSend(groupId, clientId);
    return;
  }
  const active = state.activeGroupId === groupId;
  const draft = active ? state : state.drafts[groupId];
  const retry = draft?.retryCandidate;
  const original = retry?.unconfirmedDraft;
  if (!original || retry.id !== clientId || retry.originGroupId !== groupId) return;

  // Editing text or attachments drops the retry candidate. Routing changes do
  // not, so compare those too before taking anything out of the user's hands.
  const untouched =
    draft.composerText === original.composerText &&
    draft.composerFiles === original.composerFiles &&
    draft.destGroupId === original.destGroupId &&
    draft.toText === original.toText &&
    draft.messageMode === original.messageMode &&
    draft.replyTarget === original.replyTarget &&
    draft.quotedPresentationRef === original.quotedPresentationRef &&
    draft.quotedVoiceDocumentRef === original.quotedVoiceDocumentRef;
  if (active) {
    if (untouched) state.clearComposer();
    else useComposerStore.setState({ retryCandidate: null });
  }
  if (state.drafts[groupId]?.retryCandidate?.id === clientId) {
    state.upsertDraft(groupId, () =>
      active || untouched ? null : { ...draft, retryCandidate: null },
    );
  }
}
