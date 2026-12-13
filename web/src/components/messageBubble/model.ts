import type { Actor, LedgerEvent } from "../../types";
import { CHAT_RESERVED_NAMES, labelWithId, memberLabel } from "../../utils/memberDisplayNames";
import { getRecipientDisplayName } from "../../hooks/useActorDisplayName";

const NO_NAMES: Map<string, string> = new Map();

export function buildToLabel({
  hasDestination,
  dstTo,
  recipients,
  displayNameMap,
  destinationNames = NO_NAMES,
  userLabel,
}: {
  hasDestination: boolean;
  dstGroupId: string;
  dstTo: string[];
  groupLabelById: Record<string, string>;
  recipients: string[] | undefined;
  displayNameMap: Map<string, string>;
  /**
   * Names recorded for the destination's members (a Connect message keeps them). Another
   * Group's member is never named after this Group's member with the same ID.
   */
  destinationNames?: Map<string, string>;
  /** The Group's user, named as the message head names them as an author. */
  userLabel: string;
}): string {
  if (hasDestination) {
    if (!dstTo || dstTo.length === 0) return "";
    return dstTo
      .map((recipient) => getRecipientDisplayName(recipient, destinationNames))
      .join(", ");
  }
  if (!recipients || recipients.length === 0) return "@foreman";
  // `@user` names the user too, as elsewhere in the Web; the daemon itself stores `user`.
  return recipients
    .map((recipient) =>
      recipient === "user" || recipient === "@user"
        ? userLabel
        : getRecipientDisplayName(recipient, displayNameMap),
    )
    .join(", ");
}

export function getSenderDisplayName({
  senderId,
  senderActor,
  actors,
  senderTitle,
  remoteSourceName,
  groupLabelById = {},
  displayNameMap,
}: {
  senderId: string;
  senderActor: Actor | null;
  actors: readonly Actor[];
  senderTitle?: string;
  remoteSourceName?: string;
  groupLabelById?: Record<string, string>;
  displayNameMap: Map<string, string>;
}): string {
  if (!senderId || senderId === "user") return senderId;
  const sourceName = String(remoteSourceName || "").trim();
  if ((senderId.startsWith("group_bridge:") || senderId.startsWith("connect:")) && sourceName)
    return sourceName;
  const [senderGroupId, senderActorId] = senderId.split("::", 2);
  const senderGroupLabel = String(groupLabelById[senderGroupId] || "").trim();
  if (senderGroupLabel && senderActorId) {
    const senderActorLabel =
      String(senderTitle || "").trim() || String(senderActor?.title || "").trim() || senderActorId;
    return `${senderGroupLabel}::${senderActorLabel}`;
  }
  const snapshot = String(senderTitle || "").trim();
  const current = displayNameMap.get(senderId);
  // A local sender can have been renamed or removed. Keep the recorded name and
  // distinguish it from a different member who uses that name today.
  if (!senderId.includes(":") && !senderId.startsWith("@") && senderId !== "system") {
    const label = memberLabel({ id: senderId, title: snapshot || senderActor?.title });
    if (senderActor && memberLabel(senderActor) === label) {
      // An alias must not replace the member's title. Use the map only to qualify it.
      return current === labelWithId(label, senderId) ? current : label;
    }
    const key = label.toLowerCase();
    if (
      CHAT_RESERVED_NAMES.some((name) => name.toLowerCase() === key) ||
      actors.some((actor) => actor.id !== senderId && memberLabel(actor).toLowerCase() === key)
    )
      return labelWithId(label, senderId);
  }
  return snapshot || String(senderActor?.title || "").trim() || current || senderId;
}

export function buildVisibleReadStatusEntries(
  actors: Actor[],
  readStatus: LedgerEvent["_read_status"],
): [string, boolean][] {
  if (!readStatus) return [];
  return actors
    .map((actor) => String(actor.id || ""))
    .filter((id) => id && Object.prototype.hasOwnProperty.call(readStatus, id))
    .map((id) => [id, !!readStatus[id]] as [string, boolean]);
}

export function computeObligationSummary({
  hideDirectUserObligationSummary,
  obligationStatus,
}: {
  hideDirectUserObligationSummary: boolean;
  obligationStatus: LedgerEvent["_obligation_status"];
}): { replied: number; cancelled: number; total: number } | null {
  if (hideDirectUserObligationSummary) return null;
  if (!obligationStatus || typeof obligationStatus !== "object") return null;
  const ids = Object.keys(obligationStatus).filter((id) => obligationStatus[id]?.reply_requested);
  if (ids.length === 0) return null;
  let replied = 0;
  let cancelled = 0;
  for (const id of ids) {
    // The daemon never reports both; if stale data does, count the recipient
    // once and let cancellation win, as the recipients dialog does.
    if (obligationStatus[id]?.cancelled) cancelled += 1;
    else if (obligationStatus[id]?.replied) replied += 1;
  }
  return { replied, cancelled, total: ids.length };
}
