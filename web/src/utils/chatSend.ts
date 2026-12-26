import type { Actor, LedgerEvent } from "../types";
import { formatDaemonError } from "./daemonErrorText";

export type ChatTFunction = (key: string, options?: Record<string, unknown>) => string;

export function supportsChatStreamingPlaceholder(
  actor: Pick<Actor, "runtime" | "runner" | "runner_effective">,
): boolean {
  const runtime = String(actor.runtime || "").trim();
  if (!runtime) return false;
  return runtime !== "custom";
}

export function isFormalChatMessageEvent(event: LedgerEvent): boolean {
  return String(event.kind || "").trim() === "chat.message" && !event._streaming;
}

export function isSendResultUnknown(code: unknown): boolean {
  return ["NETWORK_ERROR", "EMPTY_RESPONSE", "PARSE_ERROR"].includes(String(code || "").trim());
}

export function formatSendMessageError(args: {
  code?: unknown;
  message?: unknown;
  t: ChatTFunction;
}): string {
  const code = String(args.code || "").trim();
  const message = String(args.message || "").trim();
  if (isSendResultUnknown(code)) {
    return args.t("sendResultUnknown");
  }
  if (code === "attachment_too_large") return args.t("attachmentsTooLarge");
  const formatted = formatDaemonError({ code, message });
  return formatted || args.t("sendFailed", { defaultValue: "Failed to send message." });
}
