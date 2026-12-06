import { useComposerStore } from "../../../stores/useComposerStore";
import { hashComposerSnapshot, transcriptSeparator } from "./voiceComposerUtils";
import {
  pruneComposerAgentMentionTokens,
  pruneComposerGroupMentionTokens,
} from "../../../hooks/composerGroupMentions";

export type VoiceComposerDraftMode = "replace" | "append";

type VoiceComposerDraftResult =
  | { status: "active"; before: string; after: string }
  | { status: "draft" | "changed" | "ignored" };

export function mergeVoiceComposerDraftText(
  current: string,
  transcript: string,
  mode: VoiceComposerDraftMode,
): string {
  const text = String(transcript || "").trim();
  if (!text) return String(current || "");
  const existing = String(current || "");
  if (mode === "replace" || existing === "") return text;
  // Keep every character the user typed. A text of several lines, such as a polished
  // numbered list, starts on its own line; dictation continues the draft as running text,
  // directly after a trailing space, tab or line break.
  if (text.includes("\n") && !/\n[^\S\n]*$/.test(existing)) return `${existing}\n${text}`;
  return `${existing}${transcriptSeparator(existing, text)}${text}`;
}

export function routeVoiceTextToComposerGroup(input: {
  groupId: string;
  text: string;
  mode: VoiceComposerDraftMode;
  /** Omit only for direct dictation or an explicit user decision to apply a reviewed draft. */
  expectedSnapshotHash?: string;
}): VoiceComposerDraftResult {
  const groupId = String(input.groupId || "").trim();
  const text = String(input.text || "").trim();
  if (!groupId || !text) return { status: "ignored" };

  const state = useComposerStore.getState();
  const matches = (text: string) =>
    input.expectedSnapshotHash === undefined ||
    hashComposerSnapshot(text) === input.expectedSnapshotHash;
  if (String(state.activeGroupId || "").trim() === groupId) {
    let result: VoiceComposerDraftResult = { status: "changed" };
    state.setComposerText((before) => {
      // Check inside the same synchronous store update that applies the result.
      if (!matches(before)) return before;
      const after = mergeVoiceComposerDraftText(before, text, input.mode);
      result = { status: "active", before, after };
      return after;
    });
    return result;
  }

  let changed = false;
  state.upsertDraft(groupId, (draft) => {
    if (!matches(draft?.composerText || "")) {
      changed = true;
      return draft;
    }
    const composerText = mergeVoiceComposerDraftText(draft?.composerText || "", text, input.mode);
    return {
      ...draft,
      // Applying speech is a new edit, even if a replacement happens to match.
      retryCandidate: null,
      composerText,
      composerGroupMentionTokens: pruneComposerGroupMentionTokens({
        text: composerText,
        tokens: draft?.composerGroupMentionTokens || [],
      }),
      composerAgentMentionTokens: pruneComposerAgentMentionTokens({
        text: composerText,
        tokens: draft?.composerAgentMentionTokens || [],
      }),
      composerFiles: draft?.composerFiles || [],
      toText: draft?.toText || "",
      replyTarget: draft?.replyTarget || null,
      quotedPresentationRef: draft?.quotedPresentationRef || null,
      quotedVoiceDocumentRef: draft?.quotedVoiceDocumentRef || null,
      messageMode: draft?.messageMode || state.preferredMessageMode,
    };
  });
  return { status: changed ? "changed" : "draft" };
}
