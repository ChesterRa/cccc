import i18n from "../i18n";
import { useGroupStore, useUIStore } from "../stores";
import { requestWorkspaceNavigation } from "../stores/workspaceNavigation";
import type { Actor } from "../types";
import { isAcpAuthenticationCode, runtimeConfirmationKeys } from "../utils/runtimeConfirmationKeys";
import { isCurrentWorkAreaPosition, type WorkAreaPosition } from "./workAreaPosition";

export const RUNTIME_CONFIRMATION_REFRESH_EVENTS = new Set([
  "headless.session.started",
  "headless.session.stopped",
  "headless.session.failed",
  "headless.session.exited",
  "headless.session.resume_failed",
  "headless.thread.resume_failed",
  "headless.turn.failed",
  "headless.turn.cancelled",
]);

/** Refresh live Actor state when admission ends and the user must act. */
export function runtimeStartupNeedsUser(eventType: string, data: unknown): boolean {
  if (eventType !== "headless.session.exited") return false;
  const reason = (data as { reason?: unknown } | null)?.reason;
  return reason === "interactive_confirmation_ended" || isAcpAuthenticationCode(reason);
}

export function runtimeConfirmationRequired(result: unknown, actor?: Actor): boolean {
  const value = result as
    | { runtime_confirmation_required?: boolean; actor?: Actor }
    | null
    | undefined;
  if (typeof value?.runtime_confirmation_required === "boolean")
    return value.runtime_confirmation_required;
  if (typeof value?.actor?.runtime_confirmation_required === "boolean")
    return value.actor.runtime_confirmation_required;
  return actor?.runtime_confirmation_required === true;
}

/**
 * After the user's own start, show the Actor whose Claude prompt or Hermes setup waits for
 * them, without answering it. Where the user still is where they acted, open its terminal, whose notice
 * says what to do; where they have moved on in the same Group, say so with a way there;
 * in another Group, only say so. Returns whether the Actor awaits confirmation.
 */
export function revealRuntimeConfirmation(
  groupId: string,
  actorId: string,
  origin: WorkAreaPosition,
  result?: unknown,
  options: { noticePrefix?: string } = {},
): boolean {
  const state = useGroupStore.getState();
  const actor =
    state.selectedGroupId === groupId
      ? state.actors.find((item) => item.id === actorId)
      : undefined;
  if (!runtimeConfirmationRequired(result, actor)) return false;
  const keys = runtimeConfirmationKeys(
    (result as { actor?: Actor } | null | undefined)?.actor?.runtime ?? actor?.runtime,
  );
  const ui = useUIStore.getState();
  const sameGroup = () => useGroupStore.getState().selectedGroupId === groupId;
  const openTerminal = (automatic: boolean) =>
    requestWorkspaceNavigation(() => {
      if (automatic && !isCurrentWorkAreaPosition(origin)) {
        showWaitingNotice();
        return;
      }
      const group = useGroupStore.getState();
      if (group.selectedGroupId !== groupId || !group.actors.some((item) => item.id === actorId))
        return;
      useUIStore.getState().revealTerminal(groupId, actorId);
    });
  function showWaitingNotice() {
    const here = sameGroup();
    const label = here
      ? actor?.title || actorId
      : `${state.groups.find((group) => group.group_id === groupId)?.title || groupId} / ${actor?.title || actorId}`;
    const notice = {
      message: [options.noticePrefix, i18n.t(`actors:${keys.required}`, { label })]
        .filter(Boolean)
        .join("\n"),
      ...(here
        ? {
            actionLabel: i18n.t(`actors:${keys.openTerminal}`),
            onAction: () => openTerminal(false),
          }
        : {}),
    };
    ui.showNotice(notice);
    if (notice.onAction) {
      // A notice with an action stays until used or the prompt is answered.
      const stop = useGroupStore.subscribe((group) => {
        if (useUIStore.getState().notice !== notice) return stop();
        const current =
          group.selectedGroupId === groupId
            ? group.actors.find((item) => item.id === actorId)
            : undefined;
        if (current?.runtime_confirmation_required) return;
        stop();
        useUIStore.getState().dismissNotice();
      });
    }
  }
  if (sameGroup() && isCurrentWorkAreaPosition(origin)) {
    if (options.noticePrefix) ui.showNotice({ message: options.noticePrefix });
    openTerminal(true);
  } else {
    showWaitingNotice();
  }
  return true;
}
