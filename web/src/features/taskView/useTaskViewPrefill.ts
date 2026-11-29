import { useCallback, useEffect } from "react";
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
  const composerInGroup = useComposerStore((state) => state.activeGroupId === groupId);
  const prefixOnlyDraft = useComposerStore(
    (state) => state.activeGroupId === groupId && !!state.taskPrefillId,
  );
  const write = useCallback(
    (taskId: string) => useComposerStore.getState().setTaskPrefill(taskId, prefixFor(taskId)),
    [prefixFor],
  );

  // A failed send can restore the draft after its view has been left. Check the restored
  // prefix when it returns, as well as when the user chooses a destination outside the Group.
  useEffect(() => {
    const check = (
      state: ReturnType<typeof useComposerStore.getState>,
      previous?: ReturnType<typeof useComposerStore.getState>,
    ) => {
      if (!state.taskPrefillId) return;
      const leavesGroup =
        isRemoteReply(state.replyTarget) ||
        (!!state.destGroupId && state.destGroupId !== state.activeGroupId);
      const prefixChanged = state.taskPrefillId !== previous?.taskPrefillId;
      if (
        leavesGroup ||
        (prefixChanged && getDisplayedTaskView(state.activeGroupId)?.taskId !== state.taskPrefillId)
      ) {
        state.setComposerText("");
      }
    };
    check(useComposerStore.getState());
    return useComposerStore.subscribe(check);
  }, []);

  const viewTaskId = enabled && taskView?.groupId === groupId ? taskView.taskId : "";
  useEffect(() => {
    if (!composerInGroup) return;
    const state = useComposerStore.getState();
    if (!viewTaskId) {
      if (state.taskPrefillId) state.setComposerText("");
      return;
    }
    if (state.taskPrefillId === viewTaskId) return;
    if (state.taskPrefillId || composerTakesPrefill(groupId)) write(viewTaskId);
    // Start a draft when entering or changing views. Changes to the translation function
    // must not refill text that the user cleared or that an in-flight send consumed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [composerInGroup, groupId, viewTaskId]);

  const refillAfterSend = useCallback(
    (sentGroupId: string, sentTaskId: string) => {
      if (!enabled || getDisplayedTaskView(sentGroupId)?.taskId !== sentTaskId) return;
      if (composerTakesPrefill(sentGroupId)) write(sentTaskId);
    },
    [enabled, write],
  );

  return { prefixOnlyDraft, refillAfterSend };
}
