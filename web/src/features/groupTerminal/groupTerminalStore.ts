import { create } from "zustand";
import {
  fetchGroupTerminalStatus,
  startGroupTerminal,
  stopGroupTerminal,
  type GroupTerminalStatus,
} from "../../services/api/groupTerminal";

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
  const applyStatus = (groupId: string, status: GroupTerminalStatus) =>
    update(groupId, {
      running: status.running && Boolean(status.generation),
      generation: status.running ? status.generation : null,
      loaded: true,
    });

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
        if (entry.failure?.action === "status") update(groupId, { failure: null });
        return;
      }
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
  };
});

export function useGroupTerminal(groupId: string): GroupTerminalEntry {
  return useGroupTerminalStore((state) => state.byGroup[groupId] ?? EMPTY_GROUP_TERMINAL);
}
