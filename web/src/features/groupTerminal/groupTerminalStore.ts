import { create } from "zustand";
import type { ApiResponse } from "../../services/api/base";
import {
  clearGroupTerminalPaste,
  decideGroupTerminalLock,
  endGroupTerminalCollab,
  fetchGroupTerminalStatus,
  inviteToGroupTerminal,
  pauseGroupTerminalAgent,
  startGroupTerminal,
  stopGroupTerminal,
  unlockGroupTerminal,
  type GroupTerminalInviteeRequest,
  type GroupTerminalStatus,
} from "../../services/api/groupTerminal";
import {
  latestWriteKey,
  parseGroupTerminalCollaboration,
  type GroupTerminalCollaboration,
} from "./groupTerminalCollaborationModel";

export type GroupTerminalFailure = {
  action: "status" | "start" | "stop";
  code: string;
  message: string;
};

export type GroupTerminalEntry = {
  running: boolean;
  generation: string | null;
  /** True once this page has read the Group's status. */
  loaded: boolean;
  /** An open or close request in flight. */
  pending: "start" | "stop" | null;
  /** The last open or close failure, shown until the next attempt; or a first status read that failed. */
  failure: GroupTerminalFailure | null;
  /** A command the user brought from a reply, waiting beside the terminal. */
  prepared: string | null;
  /** Who works in the running terminal with the user, for its generation. */
  collaboration: GroupTerminalCollaboration | null;
  /** A collaboration change in flight. */
  collaborating: boolean;
  /** Why the last collaboration change failed, until dismissed or the next change. */
  collaborationFailure: { code: string; message: string } | null;
  /** When this page saw the invited agent send a new input (this page's clock). */
  inputSeenAt: number;
  /** Whether Chet could be invited at the last status read; null when no read said. */
  chetAvailable: boolean | null;
};

/** An open that answered with a shell that had already ended. */
export const EXITED_AT_START = "group_terminal_exited_at_start";

export const EMPTY_GROUP_TERMINAL: GroupTerminalEntry = {
  running: false,
  generation: null,
  loaded: false,
  pending: null,
  failure: null,
  prepared: null,
  collaboration: null,
  collaborating: false,
  collaborationFailure: null,
  inputSeenAt: 0,
  chetAvailable: null,
};

type GroupTerminalState = {
  byGroup: Record<string, GroupTerminalEntry>;
  /** Reads the status. Never starts a shell. */
  refresh: (groupId: string) => Promise<void>;
  /** Only an explicit user action may call this: it starts a shell. */
  start: (groupId: string, size?: { cols: number; rows: number }) => Promise<void>;
  stop: (groupId: string, generation: string) => Promise<void>;
  prepare: (groupId: string, command: string) => void;
  discardPrepared: (groupId: string) => void;
  /** A collaboration state from the terminal connection; older revisions are ignored. */
  applyCollaboration: (groupId: string, generation: string, value: unknown) => void;
  invite: (groupId: string, invitee: GroupTerminalInviteeRequest) => Promise<void>;
  endCollab: (groupId: string) => Promise<void>;
  setAgentPaused: (groupId: string, paused: boolean) => Promise<void>;
  decideLock: (groupId: string, requestId: string, approve: boolean) => Promise<void>;
  unlock: (groupId: string) => Promise<void>;
  clearPaste: (groupId: string, pasteId: string) => Promise<void>;
  dismissCollaborationFailure: (groupId: string) => void;
};

// Every status read, open and close takes a number: a reply that arrives after a
// later one began is not applied, so an older observation never undoes a newer one.
const changes = new Map<string, number>();
const nextChange = (groupId: string) => {
  const value = (changes.get(groupId) ?? 0) + 1;
  changes.set(groupId, value);
  return value;
};

export const useGroupTerminalStore = create<GroupTerminalState>((set, get) => {
  const update = (groupId: string, patch: Partial<GroupTerminalEntry>) =>
    set((state) => ({
      byGroup: {
        ...state.byGroup,
        [groupId]: { ...(state.byGroup[groupId] ?? EMPTY_GROUP_TERMINAL), ...patch },
      },
    }));
  // The generation tells terminals apart; within one, a lower revision is an older state.
  const applyCollaboration = (groupId: string, generation: string | null, value: unknown) => {
    const entry = get().byGroup[groupId] ?? EMPTY_GROUP_TERMINAL;
    const next = parseGroupTerminalCollaboration(value);
    if (!next || !generation || entry.generation !== generation) return;
    if (entry.collaboration && entry.collaboration.rev > next.rev) return;
    // The first state a page reads is history; a later new input is news.
    const newInput =
      entry.collaboration !== null && latestWriteKey(next) !== latestWriteKey(entry.collaboration);
    update(groupId, {
      collaboration: next,
      ...(newInput && next.recent_writes.length > 0 ? { inputSeenAt: Date.now() } : {}),
    });
  };
  const applyStatus = (groupId: string, status: GroupTerminalStatus) => {
    const generation = status.running ? status.generation : null;
    const entry = get().byGroup[groupId] ?? EMPTY_GROUP_TERMINAL;
    update(groupId, {
      running: status.running && Boolean(status.generation),
      generation,
      loaded: true,
      // Another terminal's state never carries over.
      ...(entry.generation !== generation ? { collaboration: null } : {}),
    });
    applyCollaboration(groupId, generation, status.collaboration);
  };
  const collaborate = async (
    groupId: string,
    send: (generation: string) => Promise<ApiResponse<GroupTerminalStatus>>,
  ) => {
    const entry = get().byGroup[groupId];
    if (!entry?.generation || entry.collaborating) return;
    const generation = entry.generation;
    update(groupId, { collaborating: true, collaborationFailure: null });
    const response = await send(generation);
    if (response.ok) {
      update(groupId, { collaborating: false });
      // A change answers for the terminal it was sent to. Only opening, closing and status
      // reads move the generation, so a late answer never brings back an older terminal.
      const { running, generation: answered, collaboration } = response.result;
      if (running && answered === generation) {
        applyCollaboration(groupId, generation, collaboration);
      } else {
        void get().refresh(groupId);
      }
      return;
    }
    const { code, message } = response.error;
    // A failure belongs to the terminal it was sent to: a terminal opened meanwhile never
    // shows it.
    const sameTerminal = get().byGroup[groupId]?.generation === generation;
    update(groupId, {
      collaborating: false,
      ...(sameTerminal ? { collaborationFailure: { code, message } } : {}),
    });
    // The terminal was reopened, or the request or paste was handled meanwhile: show
    // what holds now.
    if (code === "group_terminal_changed" || code === "group_terminal_control_changed") {
      void get().refresh(groupId);
    }
  };

  return {
    byGroup: {},
    refresh: async (groupId) => {
      if (!groupId || get().byGroup[groupId]?.pending) return;
      const change = nextChange(groupId);
      const response = await fetchGroupTerminalStatus(groupId);
      if (changes.get(groupId) !== change) return;
      const entry = get().byGroup[groupId] ?? EMPTY_GROUP_TERMINAL;
      if (response.ok) {
        applyStatus(groupId, response.result);
        // Only this read reports Chet. A reading without it says nothing, so Chet stays
        // offered and the daemon decides on invite; open and close answers leave it alone.
        const chet = response.result.chet_available;
        update(groupId, {
          chetAvailable: typeof chet === "boolean" ? chet : null,
          ...(entry.failure?.action === "status" ? { failure: null } : {}),
        });
        return;
      }
      // A failed read leaves Chet unknown rather than keeping an old "unavailable".
      update(groupId, { chetAvailable: null });
      // Later failed reads keep the last known state; without one, say so. Opening
      // stays possible: it returns the running terminal when there is one.
      if (!entry.loaded) {
        update(groupId, {
          failure: { action: "status", code: response.error.code, message: response.error.message },
        });
      }
    },
    start: async (groupId, size) => {
      if (!groupId || get().byGroup[groupId]?.pending) return;
      nextChange(groupId);
      update(groupId, { pending: "start", failure: null });
      const response = await startGroupTerminal(groupId, size);
      nextChange(groupId);
      if (response.ok) {
        applyStatus(groupId, response.result);
        // A shell that ends as it starts (a broken login profile, a login shell that
        // refuses sessions) would otherwise just show the open button again.
        update(groupId, {
          pending: null,
          failure: response.result.running
            ? null
            : { action: "start", code: EXITED_AT_START, message: "" },
        });
        return;
      }
      update(groupId, {
        pending: null,
        failure: { action: "start", code: response.error.code, message: response.error.message },
      });
    },
    stop: async (groupId, generation) => {
      if (!groupId || get().byGroup[groupId]?.pending) return;
      nextChange(groupId);
      update(groupId, { pending: "stop", failure: null });
      const response = await stopGroupTerminal(groupId, generation);
      nextChange(groupId);
      if (response.ok) {
        applyStatus(groupId, response.result);
        update(groupId, { pending: null });
        return;
      }
      update(groupId, {
        pending: null,
        failure: { action: "stop", code: response.error.code, message: response.error.message },
      });
      // Someone reopened it in the meantime: show the terminal that runs now.
      if (response.error.code === "group_terminal_changed") void get().refresh(groupId);
    },
    prepare: (groupId, command) => update(groupId, { prepared: command }),
    discardPrepared: (groupId) => update(groupId, { prepared: null }),
    applyCollaboration,
    invite: (groupId, invitee) =>
      collaborate(groupId, (generation) => inviteToGroupTerminal(groupId, generation, invitee)),
    endCollab: (groupId) =>
      collaborate(groupId, (generation) => endGroupTerminalCollab(groupId, generation)),
    setAgentPaused: (groupId, paused) =>
      collaborate(groupId, (generation) => pauseGroupTerminalAgent(groupId, generation, paused)),
    decideLock: (groupId, requestId, approve) =>
      collaborate(groupId, (generation) =>
        decideGroupTerminalLock(groupId, generation, requestId, approve),
      ),
    unlock: (groupId) =>
      collaborate(groupId, (generation) => unlockGroupTerminal(groupId, generation)),
    clearPaste: (groupId, pasteId) =>
      collaborate(groupId, (generation) => clearGroupTerminalPaste(groupId, generation, pasteId)),
    dismissCollaborationFailure: (groupId) => update(groupId, { collaborationFailure: null }),
  };
});

export function useGroupTerminal(groupId: string): GroupTerminalEntry {
  return useGroupTerminalStore((state) => state.byGroup[groupId] ?? EMPTY_GROUP_TERMINAL);
}
