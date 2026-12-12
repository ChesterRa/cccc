import { isWebModelRuntime } from "../../types";

/** Who works in a Group's terminal with the user, as the daemon reports it. */
export type GroupTerminalInvitee = { kind: "member"; actor_id: string } | { kind: "chet" };

/** An agent's request to be the only one typing for a step, or the lock it holds. */
export type GroupTerminalLock = {
  request_id: string;
  reason: string;
  /** The length the agent asked for. */
  minutes: number;
  /** When a held lock ends; only meaningful while held. */
  expires_at_ms: number;
  held: boolean;
};

/** One input the invited agent actually sent. */
export type GroupTerminalWrite = {
  at_ms: number;
  action: "run" | "keys";
  text: string;
  result: "written" | "uncertain";
};

export type GroupTerminalCollaboration = {
  /** Rises with every published change within one terminal generation. */
  rev: number;
  invited: GroupTerminalInvitee | null;
  paused: boolean;
  lock: GroupTerminalLock | null;
  /** A paste that reached the terminal only in part, until the user confirms it is handled. */
  interrupted_paste_id: string | null;
  /** Newest first. */
  recent_writes: GroupTerminalWrite[];
};

const record = (value: unknown): Record<string, unknown> | null =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;

const finite = (value: unknown, fallback = 0) =>
  typeof value === "number" && Number.isFinite(value) ? value : fallback;

function invitee(value: unknown): GroupTerminalInvitee | null {
  const item = record(value);
  if (item?.kind === "chet") return { kind: "chet" };
  if (item?.kind === "member" && typeof item.actor_id === "string" && item.actor_id) {
    return { kind: "member", actor_id: item.actor_id };
  }
  return null;
}

function lock(value: unknown): GroupTerminalLock | null {
  const item = record(value);
  if (!item || typeof item.request_id !== "string" || !item.request_id) return null;
  return {
    request_id: item.request_id,
    reason: typeof item.reason === "string" ? item.reason : "",
    minutes: finite(item.minutes),
    expires_at_ms: finite(item.expires_at_ms),
    held: item.held === true,
  };
}

// Only inputs that reached the terminal, in full or possibly in part, are shown.
function write(value: unknown): GroupTerminalWrite | null {
  const item = record(value);
  if (!item || (item.action !== "run" && item.action !== "keys")) return null;
  if (item.result !== "written" && item.result !== "uncertain") return null;
  return {
    at_ms: finite(item.at_ms),
    action: item.action,
    text: typeof item.text === "string" ? item.text : "",
    result: item.result,
  };
}

/** Reads the daemon's collaboration state; anything that is not one reads as none. */
export function parseGroupTerminalCollaboration(value: unknown): GroupTerminalCollaboration | null {
  const item = record(value);
  if (!item) return null;
  const pasteId = item.interrupted_paste_id;
  return {
    rev: finite(item.rev),
    invited: invitee(item.invited),
    paused: item.paused === true,
    lock: lock(item.lock),
    interrupted_paste_id: typeof pasteId === "string" && pasteId ? pasteId : null,
    recent_writes: Array.isArray(item.recent_writes)
      ? item.recent_writes.map(write).filter((entry): entry is GroupTerminalWrite => entry !== null)
      : [],
  };
}

/** A Group member, as the Group's actor list describes it. */
export type GroupTerminalMember = {
  id: string;
  title?: string;
  running?: boolean;
  enabled?: boolean;
  runtime?: string;
  external_session_kind?: "local" | "device";
};

/**
 * Whether the member could work in the terminal once it runs: the terminal never takes a
 * Web Model agent or another device's session.
 */
export function mayJoinGroupTerminal(member: GroupTerminalMember): boolean {
  return member.external_session_kind !== "device" && !isWebModelRuntime(member.runtime);
}

/**
 * Whether the member can work in the terminal now: the daemon accepts only a running,
 * enabled member on this machine, never a Web Model agent or another device's session.
 */
export function canJoinGroupTerminal(member: GroupTerminalMember): boolean {
  return member.running === true && member.enabled !== false && mayJoinGroupTerminal(member);
}

/** The invited agent's name as the user knows it, or null when no one is invited. */
export function inviteeName(
  collaboration: GroupTerminalCollaboration | null,
  members: GroupTerminalMember[],
  chet: string,
): string | null {
  const invited = collaboration?.invited;
  if (!invited) return null;
  if (invited.kind === "chet") return chet;
  return members.find((member) => member.id === invited.actor_id)?.title || invited.actor_id;
}

/** Tells two inputs apart: the newest one, or none. */
export function latestWriteKey(collaboration: GroupTerminalCollaboration | null): string {
  const latest = collaboration?.recent_writes[0];
  return latest ? `${latest.at_ms}\u0000${latest.action}\u0000${latest.text}` : "";
}
