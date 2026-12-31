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
  const first = new Map<string, string | null>(reserved.map((name) => [name.toLowerCase(), null]));
  const qualify = new Set<string>();
  for (const member of members) {
    if (!member.id) continue;
    const label = memberLabel(member);
    labels.set(member.id, label);
    const key = label.toLowerCase();
    const previous = first.get(key);
    if (previous === undefined) first.set(key, member.id);
    else {
      if (previous) qualify.add(previous);
      qualify.add(member.id);
    }
  }
  // A generated label like "Reviewer · b" can itself be someone's name.
  // Set iteration visits newly added IDs too, qualifying each at most once.
  for (const id of qualify) {
    const label = labelWithId(labels.get(id)!, id);
    labels.set(id, label);
    const other = first.get(label.toLowerCase());
    if (other) qualify.add(other);
  }
  return labels;
}
