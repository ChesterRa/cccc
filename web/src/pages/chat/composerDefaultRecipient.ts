import type { GroupSettings } from "../../types";

/**
 * Who gets a message nobody was chosen for, when the composer can say it for certain. A reply and
 * another Group follow their own rules, and settings that have not arrived are unknown, not
 * "foreman". A chosen or no longer available recipient replaces the default. A message that asks
 * for a reply goes to the foreman whatever the Group's default is.
 */
export function composerDefaultRecipient(input: {
  defaultSendTo: GroupSettings["default_send_to"] | undefined;
  ordinaryMessage: boolean;
  requestReply: boolean;
  hasMembers: boolean;
  hasRecipients: boolean;
}): "@foreman" | "@all" | null {
  if (!input.ordinaryMessage || !input.hasMembers || input.hasRecipients) return null;
  if (input.defaultSendTo === "foreman") return "@foreman";
  if (input.requestReply && input.defaultSendTo === "broadcast") return "@foreman";
  return input.defaultSendTo === "broadcast" ? "@all" : null;
}
