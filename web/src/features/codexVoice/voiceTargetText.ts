import type { TFunction } from "i18next";
import type { VoiceTarget, VoiceTargetView } from "../../services/api/codexVoice";

export const CHET_TARGET_KEY = "chet";

/** One key per agent: Chet, or a member of one Group, so namesakes in two Groups stay apart. */
export function voiceTargetKey(target: VoiceTarget): string {
  return target.kind === "chet" ? CHET_TARGET_KEY : `member|${target.group_id}|${target.actor_id}`;
}

/** How much of a Group's title a compact label keeps, so the member's name after it shows. */
const COMPACT_GROUP_CHARACTERS = 6;

/** A Group's title, clipped for a compact label. */
export function compactGroupTitle(title: string): string {
  const characters = Array.from(title);
  return characters.length > COMPACT_GROUP_CHARACTERS
    ? `${characters.slice(0, COMPACT_GROUP_CHARACTERS).join("")}…`
    : title;
}

/**
 * "Chet", or a member with its Group so that namesakes in two Groups read apart. A compact
 * label clips a long Group title, for lines where the name and what follows it must stay in view.
 */
export function voiceTargetLabel(t: TFunction, target: VoiceTargetView, compact = false): string {
  if (target.kind === "chet") return "Chet";
  const group = target.group_title || target.group_id;
  return t("chat:voiceTarget.member", {
    group: compact ? compactGroupTitle(group) : group,
    name: target.name,
  });
}
