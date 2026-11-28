import { useCallback, useEffect, useState } from "react";
import { hasComposerDraft, useComposerStore } from "../../stores/useComposerStore";
import type { ReplyTarget } from "../../types";
import type { TaskView } from "./taskViewStore";
import { getDisplayedTaskView } from "./taskViewStore";

function isRemoteReply(target: ReplyTarget): boolean {
  return (
    !!target &&
    (!!target.connectInstanceId || !!target.remoteDstGroupId || target.by.includes("::"))
  );
}

/** A prefix the task's view wrote into an empty draft, which the user has not edited since. */
type Prefill = { groupId: string; taskId: string; text: string };

function composerTakesPrefill(groupId: string): boolean {
  const state = useComposerStore.getState();
  return (
    state.activeGroupId === groupId &&
    (!state.destGroupId || state.destGroupId === groupId) &&
    !state.retryCandidate &&
    !hasComposerDraft(state)
  );
}

/**
 * Starts an empty draft in a task's view with the task's number ("Re T98: "), so a message
 * written there names the task in its own text, which is what ties it to the task. The prefix
 * belongs to the view only while untouched: an edit makes the draft the user's, switching to
 * another task swaps an untouched prefix, and leaving the view clears an untouched one.
 */
export function useTaskViewPrefill(
  groupId: string,
  taskView: TaskView | null,
  enabled: boolean,
  prefixFor: (taskId: string) => string,
): { prefixOnlyDraft: boolean; refillAfterSend: (groupId: string, taskId: string) => void } {
  const [prefill, setPrefill] = useState<Prefill | null>(null);
  const write = useCallback(
    (targetGroupId: string, taskId: string) => {
      const text = prefixFor(taskId);
      useComposerStore.getState().setComposerText(text);
      setPrefill({ groupId: targetGroupId, taskId, text });
    },
    [prefixFor],
  );

  // Watched outside React so typing re-renders nothing here. Any change of this Group's draft
  // away from the prefix makes the draft the user's, even if they later type the same words
  // again. A reply or a destination outside this Group must not carry this Group's task number,
  // so an untouched prefix is taken back when one is chosen.
  useEffect(() => {
    if (!prefill) return;
    const check = (state: ReturnType<typeof useComposerStore.getState>) => {
      if (state.activeGroupId !== prefill.groupId) return;
      const leavesGroup =
        isRemoteReply(state.replyTarget) ||
        (!!state.destGroupId && state.destGroupId !== prefill.groupId);
      if (leavesGroup && state.composerText === prefill.text) state.setComposerText("");
      if (leavesGroup || state.composerText !== prefill.text) setPrefill(null);
    };
    check(useComposerStore.getState());
    return useComposerStore.subscribe(check);
  }, [prefill]);

  const viewGroupId = taskView?.groupId ?? "";
  const viewTaskId = taskView?.taskId ?? "";
  useEffect(() => {
    let current = prefill;
    const inView = enabled && !!viewTaskId && viewGroupId === groupId;
    if (current && (!inView || current.groupId !== viewGroupId)) {
      // Leaving the view: clear the untouched prefix from the Group it was written in, whether
      // that draft is still on screen or already stored behind another Group.
      const left = current;
      const store = useComposerStore.getState();
      if (store.activeGroupId === left.groupId) {
        if (store.composerText === left.text) store.setComposerText("");
      } else {
        store.upsertDraft(left.groupId, (draft) => {
          if (!draft || draft.composerText !== left.text) return draft;
          const cleared = { ...draft, composerText: "" };
          return hasComposerDraft(cleared) ? cleared : null;
        });
      }
      setPrefill(null);
      current = null;
    }
    if (!inView) return;
    if (current && current.groupId === viewGroupId && current.taskId !== viewTaskId) {
      if (useComposerStore.getState().composerText === current.text) write(groupId, viewTaskId);
      return;
    }
    if (!current && composerTakesPrefill(groupId)) write(groupId, viewTaskId);
    // Only entering, switching or leaving the view writes the prefix; the draft's own changes
    // are handled above.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, groupId, viewGroupId, viewTaskId]);

  const refillAfterSend = useCallback(
    (sentGroupId: string, sentTaskId: string) => {
      if (!enabled || getDisplayedTaskView(sentGroupId)?.taskId !== sentTaskId) return;
      if (composerTakesPrefill(sentGroupId)) write(sentGroupId, sentTaskId);
    },
    [enabled, write],
  );

  // A boolean selector: the composer's keystrokes re-render nothing unless this answer changes.
  const prefixOnlyDraft = useComposerStore(
    (state) =>
      !!prefill && state.activeGroupId === prefill.groupId && state.composerText === prefill.text,
  );
  return { prefixOnlyDraft, refillAfterSend };
}
