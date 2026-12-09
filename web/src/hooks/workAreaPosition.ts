import { useGroupStore, useUIStore } from "../stores";
import { readTerminalPaneLimit, type TerminalPaneLimit } from "../stores/terminalPaneLimit";
import { getChatSession, type GroupWorkView, type MobileSurface } from "../stores/useUIStore";

export type WorkAreaPosition = {
  groupId: string;
  view: GroupWorkView;
  mobileSurface: MobileSurface | null;
  terminalPage: number | null;
  paneLimit: TerminalPaneLimit | null;
  revealNonce: number;
  focusedTerminal: string | null;
};

export function readWorkAreaPosition(
  groupId = useGroupStore.getState().selectedGroupId,
  ui = useUIStore.getState(),
): WorkAreaPosition {
  const { workView, mobileSurface, terminalPage } = getChatSession(groupId, ui.chatSessions);
  const terminals = workView === "terminals";
  // Typing in another PTY can leave the page and reveal nonce unchanged.
  const focusedPane = terminals
    ? document.activeElement
        ?.closest(".xterm")
        ?.closest<HTMLElement>("[data-runtime-group-id][data-runtime-actor-id]")
    : null;
  return {
    groupId,
    view: workView,
    mobileSurface: ui.isSmallScreen ? mobileSurface : null,
    terminalPage: terminals ? terminalPage : null,
    paneLimit: terminals ? readTerminalPaneLimit() : null,
    revealNonce: ui.terminalRevealNonce,
    focusedTerminal:
      focusedPane?.dataset.runtimeGroupId === groupId
        ? (focusedPane.dataset.runtimeActorId ?? null)
        : null,
  };
}

export function isCurrentWorkAreaPosition(origin: WorkAreaPosition): boolean {
  const current = readWorkAreaPosition();
  return (
    origin.groupId === current.groupId &&
    origin.view === current.view &&
    origin.mobileSurface === current.mobileSurface &&
    origin.terminalPage === current.terminalPage &&
    origin.paneLimit === current.paneLimit &&
    origin.revealNonce === current.revealNonce &&
    origin.focusedTerminal === current.focusedTerminal
  );
}
