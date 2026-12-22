import type { ChatMessageData } from "../types";

export function getMessageInsight(data: unknown): string {
  if (!data || typeof data !== "object") return "";
  const value = (data as { insight?: unknown }).insight;
  return typeof value === "string" ? value.trim() : "";
}

export function appendQuotedOriginalPerspective(
  text: string,
  insight: string,
  sourceActor = "sender",
): string {
  const body = String(text || "").trim();
  const perspective = String(insight || "").trim();
  if (!perspective) return body;
  const actor = String(sourceActor || "sender").trim() || "sender";
  const projection = `Original sender perspective (quoted from ${actor}):\n${perspective}`;
  return body ? `${body}\n\n${projection}` : projection;
}

/**
 * The body a forward carries: the sender's note, then the original text under a line naming who
 * wrote it, then the original's perspective.
 */
export function forwardedMessageText(
  note: string,
  source: { by?: unknown; data?: unknown } | null,
): string {
  const data = source?.data as ChatMessageData | null | undefined;
  const original = typeof data?.text === "string" ? data.text.trim() : "";
  const by = String(source?.by || "").trim() || "sender";
  // Everyone on a connected instance writes under its one channel ID.
  const member = data?.src_instance_id && data.source_user_id;
  const author = member ? `${by}/${member}` : by;
  const body = [note.trim(), original && `Original message (from ${author}):\n${original}`]
    .filter(Boolean)
    .join("\n\n");
  return appendQuotedOriginalPerspective(body, getMessageInsight(data), author);
}
