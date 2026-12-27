import {
  pruneComposerAgentMentionTokens,
  pruneComposerGroupMentionTokens,
  type ComposerAgentMentionToken,
  type ComposerGroupMentionToken,
} from "../hooks/composerGroupMentions";
import type { WebAccessSession } from "../types";
import type { ComposerMessageMode } from "./composerMessageMode";
import type { ComposerState, GroupDraft } from "./useComposerStore";

/**
 * Unsent composer text survives a reload of the same tab. Only a draft whose meaning is fully
 * described by its text, recipients, send mode and mentions is kept; attachments, replies, quotes
 * and failed-send retries stay in memory as before. Entries live in sessionStorage, so each tab
 * keeps its own and closing the tab removes them.
 */

const ENTRY_PREFIX = "cccc:composer-draft:";
const MAX_TEXT_LENGTH = 64 * 1024;
const MESSAGE_MODES: readonly ComposerMessageMode[] = ["send", "request_reply", "mail"];

type StoredDraft = {
  v: 1;
  key: string;
  text: string;
  toText: string;
  messageMode: ComposerMessageMode;
  agentMentions: ComposerAgentMentionToken[];
  groupMentions: ComposerGroupMentionToken[];
};

type DraftFields = Pick<
  GroupDraft,
  | "composerText"
  | "composerFiles"
  | "toText"
  | "replyTarget"
  | "quotedPresentationRef"
  | "quotedVoiceDocumentRef"
  | "messageMode"
  | "destGroupId"
  | "retryCandidate"
  | "composerAgentMentionTokens"
  | "composerGroupMentionTokens"
>;

/**
 * The credential this browser holds, as the Web server reports it. A user_id is a label that
 * several tokens may share, so token sessions are told apart by the token's public ID.
 */
export function webIdentityKey(session: WebAccessSession | null | undefined): string | null {
  if (session?.principal_kind === "local") return "local:local";
  const tokenId = String(session?.token_id || "").trim();
  return session?.principal_kind === "token" && tokenId ? `token:${tokenId}` : null;
}

export function composerDraftEntryKey(groupId: string): string {
  return `${ENTRY_PREFIX}${groupId}`;
}

function storedDraftFor(
  groupId: string,
  draft: DraftFields,
  key: string,
  taskPrefillId = "",
): StoredDraft | null {
  const text = draft.composerText;
  if (taskPrefillId || !text.trim() || text.length > MAX_TEXT_LENGTH) return null;
  if (draft.composerFiles.length > 0 || draft.replyTarget || draft.retryCandidate) return null;
  if (draft.quotedPresentationRef || draft.quotedVoiceDocumentRef) return null;
  if (draft.destGroupId && draft.destGroupId !== groupId) return null;
  const groupMentions = draft.composerGroupMentionTokens ?? [];
  if (groupMentions.some((mention) => mention.remote)) return null;
  return {
    v: 1,
    key,
    text,
    toText: draft.toText,
    messageMode: draft.messageMode,
    agentMentions: (draft.composerAgentMentionTokens ?? []).map(
      ({ actorId, token, start, end, scope }) => ({ actorId, token, start, end, scope }),
    ),
    groupMentions: groupMentions.map(({ groupId: mentionGroupId, token, start, end }) => ({
      groupId: mentionGroupId,
      token,
      start,
      end,
    })),
  };
}

/** The entries this tab should hold for `key`: the active composer and every other Group draft. */
export function desiredComposerDraftEntries(
  state: ComposerState,
  key: string,
): Map<string, string> {
  const entries = new Map<string, string>();
  const activeGroupId = state.activeGroupId.trim();
  if (activeGroupId) {
    const entry = storedDraftFor(activeGroupId, state, key, state.taskPrefillId);
    if (entry) entries.set(activeGroupId, JSON.stringify(entry));
  }
  for (const [groupId, draft] of Object.entries(state.drafts)) {
    // The active Group's saved entry may predate edits; its composer fields are the draft.
    if (groupId === activeGroupId) continue;
    const entry = storedDraftFor(groupId, draft, key);
    if (entry) entries.set(groupId, JSON.stringify(entry));
  }
  return entries;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isOffset(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0;
}

function agentMentions(value: unknown): ComposerAgentMentionToken[] | null {
  if (!Array.isArray(value)) return null;
  const mentions: ComposerAgentMentionToken[] = [];
  for (const item of value) {
    if (
      !isRecord(item) ||
      typeof item.actorId !== "string" ||
      typeof item.token !== "string" ||
      !isOffset(item.start) ||
      !isOffset(item.end) ||
      (item.scope !== "selected" && item.scope !== "destination")
    ) {
      return null;
    }
    mentions.push({
      actorId: item.actorId,
      token: item.token,
      start: item.start,
      end: item.end,
      scope: item.scope,
    });
  }
  return mentions;
}

function groupMentions(value: unknown): ComposerGroupMentionToken[] | null {
  if (!Array.isArray(value)) return null;
  const mentions: ComposerGroupMentionToken[] = [];
  for (const item of value) {
    if (
      !isRecord(item) ||
      typeof item.groupId !== "string" ||
      typeof item.token !== "string" ||
      !isOffset(item.start) ||
      !isOffset(item.end) ||
      "remote" in item
    ) {
      return null;
    }
    mentions.push({ groupId: item.groupId, token: item.token, start: item.start, end: item.end });
  }
  return mentions;
}

/** A stored entry back as a Group draft, or null when it cannot reproduce the same send. */
export function parseComposerDraftEntry(
  raw: string | null,
  key: string,
  groupId: string,
): GroupDraft | null {
  if (!raw) return null;
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!isRecord(value) || value.v !== 1 || value.key !== key) return null;
  const { text, toText, messageMode } = value;
  if (typeof text !== "string" || !text.trim() || text.length > MAX_TEXT_LENGTH) return null;
  if (typeof toText !== "string") return null;
  if (!MESSAGE_MODES.includes(messageMode as ComposerMessageMode)) return null;
  const agents = agentMentions(value.agentMentions);
  const groups = groupMentions(value.groupMentions);
  if (!agents || !groups) return null;
  // A mention that no longer matches the text would change what the restored draft means.
  const liveAgents = pruneComposerAgentMentionTokens({ text, tokens: agents });
  const liveGroups = pruneComposerGroupMentionTokens({ text, tokens: groups });
  if (liveAgents.length !== agents.length || liveGroups.length !== groups.length) return null;
  return {
    composerText: text,
    composerFiles: [],
    toText,
    replyTarget: null,
    quotedPresentationRef: null,
    quotedVoiceDocumentRef: null,
    messageMode: messageMode as ComposerMessageMode,
    destGroupId: groupId,
    retryCandidate: null,
    composerAgentMentionTokens: liveAgents,
    composerGroupMentionTokens: liveGroups,
  };
}

function storedGroupIds(storage: Storage): string[] {
  const groupIds: string[] = [];
  for (let index = 0; index < storage.length; index += 1) {
    const name = storage.key(index);
    if (name?.startsWith(ENTRY_PREFIX)) groupIds.push(name.slice(ENTRY_PREFIX.length));
  }
  return groupIds;
}

function entryOwner(raw: string | null): unknown {
  try {
    const value: unknown = JSON.parse(raw || "null");
    return isRecord(value) ? value.key : null;
  } catch {
    return null;
  }
}

/**
 * Read this tab's drafts for `key` in the Groups it can see now. Every other entry, including
 * one left by another credential, is deleted.
 */
export function takeComposerDraftEntries(
  storage: Storage,
  key: string,
  visibleGroupIds: ReadonlySet<string>,
): Record<string, GroupDraft> {
  const drafts: Record<string, GroupDraft> = {};
  for (const groupId of storedGroupIds(storage)) {
    const name = composerDraftEntryKey(groupId);
    const draft = visibleGroupIds.has(groupId)
      ? parseComposerDraftEntry(storage.getItem(name), key, groupId)
      : null;
    if (draft) drafts[groupId] = draft;
    else storage.removeItem(name);
  }
  return drafts;
}

/** Remove every entry another credential left, before anything of `key` is read or written. */
export function dropOtherComposerDraftEntries(storage: Storage, key: string): void {
  for (const groupId of storedGroupIds(storage)) {
    const name = composerDraftEntryKey(groupId);
    if (entryOwner(storage.getItem(name)) !== key) storage.removeItem(name);
  }
}

/** Keeps the tab's entries equal to the composer state; writes only what changed. */
export function createComposerDraftWriter(
  storage: Storage,
  key: string,
): (state: ComposerState, only?: ReadonlySet<string>) => void {
  const written = new Map<string, string>();
  for (const groupId of storedGroupIds(storage)) {
    const raw = storage.getItem(composerDraftEntryKey(groupId));
    if (raw !== null && entryOwner(raw) === key) written.set(groupId, raw);
  }
  return (state, only) => {
    const desired = desiredComposerDraftEntries(state, key);
    for (const groupId of [...written.keys()]) {
      if ((only && !only.has(groupId)) || desired.has(groupId)) continue;
      try {
        storage.removeItem(composerDraftEntryKey(groupId));
      } catch {
        void 0;
      }
      written.delete(groupId);
    }
    for (const [groupId, raw] of desired) {
      if ((only && !only.has(groupId)) || written.get(groupId) === raw) continue;
      const name = composerDraftEntryKey(groupId);
      try {
        storage.setItem(name, raw);
        written.set(groupId, raw);
      } catch {
        // A full or blocked store keeps the draft in memory only; never leave an older copy.
        try {
          storage.removeItem(name);
        } catch {
          void 0;
        }
        written.delete(groupId);
      }
    }
  };
}
