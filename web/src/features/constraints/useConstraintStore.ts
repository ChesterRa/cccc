import { create } from "zustand";

import {
  constraintsRevision,
  dropConstraint,
  fetchContext,
  keepConstraint,
  type ApiResponse,
} from "../../services/api";
import { beginContextRequest, isLatestContextRequest } from "../../stores/groupStoreCore";
import { useGroupStore } from "../../stores/useGroupStore";
import type { GroupContext } from "../../types";
import { constraintEntries, type ConstraintEntry } from "./entries";

/** A constraint the user just withdrew here. It stays in view, with its undo, until they leave. */
export interface RemovedConstraint extends ConstraintEntry {
  /**
   * The revision an undo answers to: the removal's own, so it cannot overrule a later change.
   * Unknown when the answer to the removal was lost: somebody else may have taken it out.
   */
  revision?: number;
}

/**
 * What went wrong with one constraint: `changed` when the list may have moved on before an undo,
 * `unknown` when neither the answer nor the list could be read.
 */
export type ConstraintProblem =
  | { kind: "changed" | "unknown" }
  | { kind: "failed"; message: string };

interface ConstraintState {
  /** The Group these belong to: the one that is open. */
  groupId: string;
  removed: RemovedConstraint[];
  busy: Record<string, true>;
  problems: Record<string, ConstraintProblem>;
  drop: (groupId: string, entry: ConstraintEntry) => Promise<void>;
  undo: (groupId: string, entry: RemovedConstraint) => Promise<void>;
}

const EMPTY: Pick<ConstraintState, "removed" | "busy" | "problems"> = {
  removed: [],
  busy: {},
  problems: {},
};

function without<T>(record: Record<string, T>, id: string): Record<string, T> {
  const { [id]: _, ...rest } = record;
  return rest;
}

/**
 * Adds one that was just withdrawn, so that all of them keep the places they had: the index of
 * each says how many constraints in force come before it.
 */
export function withWithdrawn(
  removed: RemovedConstraint[],
  entry: RemovedConstraint,
): RemovedConstraint[] {
  const others = removed.filter((item) => item.id !== entry.id);
  return [
    ...others.filter((item) => item.index <= entry.index),
    entry,
    ...others
      .filter((item) => item.index > entry.index)
      .map((item) => ({ ...item, index: item.index - 1 })),
  ];
}

/** The daemon's own refusals: nothing was written. After any other error it may have been. */
const REFUSALS = ["version_conflict", "permission_denied", "invalid_args", "event_not_found"];

const problemOf = (
  error: { message: string },
  context: GroupContext | null,
  refused: boolean,
): ConstraintProblem =>
  refused || context ? { kind: "failed", message: error.message } : { kind: "unknown" };

/** How many of the constraints in force are this one: its words, from its message. */
const countOf = (context: GroupContext | null | undefined, entry: ConstraintEntry) =>
  constraintEntries(context).filter(
    (item) => item.text === entry.text && item.sourceEventId === entry.sourceEventId,
  ).length;

const isOpen = (groupId: string) => useGroupStore.getState().selectedGroupId === groupId;

/**
 * Reads the Group again. `show` puts it on the page, unless a later read is under way. The
 * caller shows it together with what it did itself, so no line leaves for a moment and takes
 * the keyboard focus along.
 */
async function readAgain(
  groupId: string,
): Promise<{ context: GroupContext | null; show: () => void }> {
  const request = beginContextRequest(groupId);
  const response: ApiResponse<GroupContext> = await fetchContext(groupId, {
    detail: "overview",
    fresh: true,
  });
  // An answer without the list's revision, such as an empty one, does not say the list is empty.
  if (!response.ok || response.result.coordination?.constraints_rev === undefined)
    return { context: null, show: () => {} };
  return {
    context: response.result,
    show: () => {
      if (isLatestContextRequest(groupId, request))
        useGroupStore.getState().setGroupContext(response.result);
    },
  };
}

export const useConstraintStore = create<ConstraintState>((set, get) => {
  const begin = (groupId: string, id: string) => {
    const state = get();
    const same = state.groupId === groupId ? state : EMPTY;
    if (same.busy[id]) return false;
    set({
      groupId,
      removed: same.removed,
      busy: { ...same.busy, [id]: true },
      problems: without(same.problems, id),
    });
    return true;
  };

  return {
    groupId: "",
    ...EMPTY,
    drop: async (groupId, entry) => {
      if (!begin(groupId, entry.id)) return;
      const response = await dropConstraint(groupId, entry.id);
      const refused = !response.ok && REFUSALS.includes(response.error.code);
      const { context, show } = await readAgain(groupId);
      if (!isOpen(groupId)) return;
      show();
      set((state) => {
        const busy = without(state.busy, entry.id);
        const gone =
          context !== null && !constraintEntries(context).some((item) => item.id === entry.id);
        // Somebody else changed or withdrew it first: it is gone, and not ours to bring back.
        if (refused && gone) return { busy };
        if (response.ok || gone) {
          // Without its receipt the removal may have been somebody else's change.
          const revision = response.ok ? constraintsRevision(response.result) : undefined;
          return { busy, removed: withWithdrawn(state.removed, { ...entry, revision }) };
        }
        const problem = problemOf(response.error, context, refused);
        return { busy, problems: { ...state.problems, [entry.id]: problem } };
      });
    },
    undo: async (groupId, entry) => {
      // Before it is put back over a change, the user looks at the list and presses again.
      const lookFirst = () =>
        set((state) => ({
          busy: without(state.busy, entry.id),
          removed: state.removed.map((item) =>
            item.id === entry.id
              ? {
                  ...item,
                  revision: useGroupStore.getState().groupContext?.coordination?.constraints_rev,
                }
              : item,
          ),
          problems: { ...state.problems, [entry.id]: { kind: "changed" } },
        }));
      if (entry.revision === undefined) return lookFirst();
      if (!begin(groupId, entry.id)) return;
      const before = countOf(useGroupStore.getState().groupContext, entry);
      const response = await keepConstraint(groupId, {
        text: entry.text,
        eventId: entry.sourceEventId || undefined,
        constraintsRev: entry.revision,
      });
      const refused = !response.ok && REFUSALS.includes(response.error.code);
      const { context, show } = await readAgain(groupId);
      if (!isOpen(groupId)) return;
      show();
      if (!response.ok && response.error.code === "version_conflict") return lookFirst();
      set((state) => {
        const busy = without(state.busy, entry.id);
        if (response.ok || (!refused && countOf(context, entry) > before))
          return { busy, removed: state.removed.filter((item) => item.id !== entry.id) };
        const problem = problemOf(response.error, context, refused);
        return { busy, problems: { ...state.problems, [entry.id]: problem } };
      });
    },
  };
});

// Leaving the Group ends the chance to undo here; the message itself is still there to go by.
useGroupStore.subscribe((state, previous) => {
  if (state.selectedGroupId !== previous.selectedGroupId)
    useConstraintStore.setState({ groupId: "", ...EMPTY });
});
