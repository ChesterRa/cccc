import { useMemo } from "react";
import { useGroupStore, useUIStore } from "../../stores";
import { readFrameProof } from "../connect/protocol";
import { useGroupTerminalStore } from "./groupTerminalStore";

/** The work area's pane ID for the Group terminal. No Actor ID can contain ":". */
export const GROUP_TERMINAL_TAB = "group:terminal";

/**
 * Only this instance's administrator gets the Group terminal, in interactive
 * Web mode and outside the Connect workbench. The server checks the same.
 */
export function useGroupTerminalAvailable(): boolean {
  const admin = useUIStore((state) => state.isWebAdmin === true && !state.webReadOnly);
  return admin && !readFrameProof(window.location);
}

/**
 * Places a command from a reply beside the Group terminal and shows the
 * terminal; the user pastes it and presses Enter. Offered only in the Group on
 * screen, whose work area holds that terminal.
 */
export function useBringToGroupTerminal(groupId: string): ((command: string) => void) | undefined {
  const available = useGroupTerminalAvailable();
  const onScreen = useGroupStore((state) => !!groupId && state.selectedGroupId === groupId);
  // The pending inbox takes the work area's place, so the terminal could not show.
  const workAreaShown = useUIStore((state) => !state.pendingInboxOpen);
  return useMemo(
    () =>
      available && onScreen && workAreaShown
        ? (command: string) => {
            useGroupTerminalStore.getState().prepare(groupId, command);
            useUIStore.getState().revealTerminal(groupId, GROUP_TERMINAL_TAB);
          }
        : undefined,
    [available, onScreen, workAreaShown, groupId],
  );
}
