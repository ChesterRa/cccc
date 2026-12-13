import type { Actor } from "../types";
import { CHET_NAME, CHET_SELECTOR } from "./chetIdentity";

type Member = Pick<Actor, "id" | "title">;

export const CHAT_RESERVED_NAMES = [
  "@all",
  "@foreman",
  "@peers",
  "@user",
  CHET_SELECTOR,
  CHET_NAME,
];

export function memberLabel(member: Member): string {
  return member.title?.trim().replace(/\s+/g, " ") || member.id;
}

export function labelWithId(label: string, id: string): string {
  return label.toLowerCase() === id.toLowerCase() ? `ID ${id}` : `${label} · ${id}`;
}

/** Only for display. Count names before hiding a folded member or the current invitee. */
export function memberDisplayNames(
  members: readonly Member[],
  reserved: readonly string[],
): Map<string, string> {
  const labels = new Map<string, string>();
  const counts = new Map(reserved.map((name) => [name.toLowerCase(), 1]));
  for (const member of members) {
    if (!member.id) continue;
    const label = memberLabel(member);
    labels.set(member.id, label);
    const key = label.toLowerCase();
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  for (const [id, label] of labels) {
    if ((counts.get(label.toLowerCase()) ?? 0) > 1) labels.set(id, labelWithId(label, id));
  }
  return labels;
}
