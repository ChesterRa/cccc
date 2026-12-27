import { useComposerStore } from "../../stores/useComposerStore";
import { usePendingPageWork } from "../../stores/usePendingPageWork";
import { useWorkspaceNavigation } from "../../stores/workspaceNavigation";
import { ccccAnswers } from "../../services/api/system";
import { claimVitePreloadReload, refetchFailedPreloads } from "../../utils/vitePreloadRecovery";
import { CONNECT_CHANNEL, readFrameProof } from "./protocol";
import { hasUnsentComposerWork } from "./composerWork";

/** Work a reload would discard: unsaved workspace edits, other pending page work or an unsent draft. */
export function hasUnsavedPageWork(): boolean {
  return (
    useWorkspaceNavigation.getState().owners.size > 0 ||
    usePendingPageWork.getState().owners.size > 0 ||
    hasUnsentComposerWork(useComposerStore.getState())
  );
}

/** The same, an answer started on a waiting card but not sent, or a field perhaps left in Settings. */
function reloadWouldDiscardWork(): boolean {
  const { hasUnsentReply, settingsMayBeUnsaved } = usePendingPageWork.getState();
  return hasUnsavedPageWork() || hasUnsentReply?.() === true || settingsMayBeUnsaved?.() === true;
}

/**
 * The reload CCCC starts by itself to load a newer build after one of its modules failed to load,
 * at most once per cooldown. It waits while the page holds work a reload would discard: the part
 * that failed shows its own error, and the user reloads after saving. Returns whether it reloads.
 */
export function reloadForNewBuild(storage?: Storage, now: number = Date.now()): boolean {
  if (reloadWouldDiscardWork() || !claimVitePreloadReload(storage, now)) return false;
  reloadPage();
  return true;
}

/** What became of a part of the page that did not load. */
export type FailedPart = "reloading" | "unreachable" | "held";

const ANSWER_MS = 4_000;
let asking: Promise<FailedPart> | undefined;

async function bringInFailedPart(): Promise<FailedPart> {
  if (!(await ccccAnswers(ANSWER_MS))) return "unreachable";
  // Looked at after each wait, since someone may start to type meanwhile.
  if (reloadWouldDiscardWork()) return "held";
  await refetchFailedPreloads(ANSWER_MS);
  return reloadForNewBuild() ? "reloading" : "held";
}

/**
 * Brings in a part of the page that did not load, because a newer build replaced it or CCCC could
 * not be reached. The browser never fetches such a part again, so the page has to reload, but only
 * once CCCC answers: until then that would put the browser's error page in place of this one.
 */
export function reloadForFailedPart(): Promise<FailedPart> {
  asking ??= bringInFailedPart().finally(() => {
    asking = undefined;
  });
  return asking;
}

/** The reload the user asked for. It asks again, with this question, only when work may be lost. */
export async function reloadPageOnRequest(question: string): Promise<void> {
  await refetchFailedPreloads(ANSWER_MS);
  if (!reloadWouldDiscardWork() || window.confirm(question)) reloadPage();
}

// React's dirty-reporting effect may not have run when a lazy import fails in
// the same turn as an edit. Report the current stores before requesting reload.
export function reloadPage() {
  const proof = readFrameProof(window.location);
  if (!proof || window.parent === window) {
    window.location.reload();
    return;
  }
  const dirty = hasUnsavedPageWork();
  const send = (message: Record<string, unknown>) =>
    window.parent.postMessage(
      { ...message, channel: CONNECT_CHANNEL, frame_id: proof.frame_id },
      proof.parent_origin,
    );
  send({ type: "workspace_dirty", dirty });
  send({ type: "reload" });
}
