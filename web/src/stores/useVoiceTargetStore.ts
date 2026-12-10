import { create } from "zustand";

import {
  fetchVoiceTargets,
  type VoiceTarget,
  type VoiceTargetRoster,
  type VoiceTargetView,
} from "../services/api/codexVoice";

export const VOICE_TARGET_STORAGE_KEY = "cccc-voice-target";
export const CHET_TARGET: VoiceTargetView = { kind: "chet", name: "Chet" };

export function sameVoiceTarget(left: VoiceTarget, right: VoiceTarget): boolean {
  if (left.kind === "chet" || right.kind === "chet") return left.kind === right.kind;
  return left.group_id === right.group_id && left.actor_id === right.actor_id;
}

function text(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

/** A saved or received target, or Chet when it is not a complete one. */
export function normalizeVoiceTarget(value: unknown): VoiceTargetView {
  if (!value || typeof value !== "object") return CHET_TARGET;
  const raw = value as Record<string, unknown>;
  if (raw.kind !== "member") return CHET_TARGET;
  const groupId = text(raw.group_id);
  const actorId = text(raw.actor_id);
  if (!groupId || !actorId) return CHET_TARGET;
  const groupTitle = text(raw.group_title);
  const runtime = text(raw.runtime);
  return {
    kind: "member",
    group_id: groupId,
    actor_id: actorId,
    name: text(raw.name) || actorId,
    ...(groupTitle ? { group_title: groupTitle } : {}),
    ...(runtime ? { runtime } : {}),
  };
}

function load(): VoiceTargetView {
  try {
    if (typeof localStorage === "undefined") return CHET_TARGET;
    const raw = localStorage.getItem(VOICE_TARGET_STORAGE_KEY);
    return raw ? normalizeVoiceTarget(JSON.parse(raw)) : CHET_TARGET;
  } catch {
    return CHET_TARGET;
  }
}

function save(target: VoiceTargetView): void {
  try {
    if (typeof localStorage === "undefined") return;
    if (target.kind === "chet") localStorage.removeItem(VOICE_TARGET_STORAGE_KEY);
    else localStorage.setItem(VOICE_TARGET_STORAGE_KEY, JSON.stringify(target));
  } catch {
    // The choice still holds for this page.
  }
}

/** The roster's entry for a member target, with the names it shows now. */
export function findRosterMember(
  roster: VoiceTargetRoster,
  target: VoiceTarget,
): VoiceTargetView | null {
  if (target.kind !== "member") return null;
  const group = roster.groups.find((item) => item.group_id === target.group_id);
  const member = group?.members.find((item) => item.actor_id === target.actor_id);
  if (!group || !member) return null;
  return {
    kind: "member",
    group_id: group.group_id,
    actor_id: member.actor_id,
    name: member.name || member.actor_id,
    group_title: group.group_title || group.group_id,
    runtime: member.runtime,
  };
}

interface VoiceTargetState {
  /** Who the next call starts with. This browser remembers it; Chet until another is chosen. */
  idle: VoiceTargetView;
  /** The last roster read that succeeded. A later failed read keeps it. */
  roster: VoiceTargetRoster | null;
  /** The latest read failed, so the list may be out of date or only offer Chet. */
  rosterFailed: boolean;
  /** The remembered member was no longer in a fresh roster, so the next call starts with Chet. */
  idleReset: VoiceTargetView | null;
  /**
   * The confirmed target of the call in progress, on this page or another, for the marks on
   * its member and Group. Written only by the voice shell; null with no call.
   */
  live: VoiceTarget | null;
  refresh: () => Promise<void>;
  choose: (target: VoiceTargetView) => void;
  setLive: (target: VoiceTarget | null) => void;
}

let readSequence = 0;

/** The realtime voice's roster and starting target, shared by every entry on the page. */
export const useVoiceTargetStore = create<VoiceTargetState>((set, get) => ({
  idle: load(),
  roster: null,
  rosterFailed: false,
  idleReset: null,
  live: null,
  refresh: async () => {
    const sequence = ++readSequence;
    const response = await fetchVoiceTargets();
    if (sequence !== readSequence) return;
    if (!response.ok) {
      set({ rosterFailed: true });
      return;
    }
    const roster = response.result;
    const { idle } = get();
    if (idle.kind === "chet") {
      set({ roster, rosterFailed: false });
      return;
    }
    const current = findRosterMember(roster, idle);
    // Only a roster that was read confirms the member has gone; a failed read changes nothing.
    const next = current ?? CHET_TARGET;
    save(next);
    set({ roster, rosterFailed: false, idle: next, idleReset: current ? null : idle });
  },
  choose: (target) => {
    const next = normalizeVoiceTarget(target);
    save(next);
    set({ idle: next, idleReset: null });
  },
  setLive: (target) => {
    const live = get().live;
    const same = target && live ? sameVoiceTarget(target, live) : target === live;
    if (!same) set({ live: target });
  },
}));
