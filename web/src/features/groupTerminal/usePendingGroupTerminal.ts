import { useCallback, useEffect, useState } from "react";
import { useGroupStore, useUIStore } from "../../stores";
import { requestWorkspaceNavigation } from "../../stores/workspaceNavigation";
import { GROUP_TERMINAL_TAB } from "./groupTerminalAccess";
import { useGroupTerminalStore } from "./groupTerminalStore";

type Pending = { groupId: string; command: string };

/**
 * Opens a Group's terminal with a command beside it, from outside that Group's
 * conversation. Selecting a Group resets the active tab, so call this hook after the
 * hook that does (useAppGroupLifecycle): its effect then runs after the reset.
 *
 * `beforeLeave` runs only once navigation may proceed, so a navigation cancelled
 * over unsaved edits leaves the caller open and prepares nothing.
 */
export function usePendingGroupTerminal(
  shownGroupId: string,
  showGroup: (groupId: string) => void,
): (groupId: string, command: string, beforeLeave?: () => void) => void {
  const [pending, setPending] = useState<Pending | null>(null);

  const open = useCallback(
    (groupId: string, command: string, beforeLeave?: () => void) => {
      requestWorkspaceNavigation(() => {
        // Showing a Group selects any ID, so a target removed while navigation waited
        // over unsaved edits must stop here: the caller stays open, nothing is placed.
        if (!useGroupStore.getState().groups.some((group) => group.group_id === groupId)) return;
        beforeLeave?.();
        showGroup(groupId);
        setPending({ groupId, command });
      });
    },
    [showGroup],
  );

  useEffect(() => {
    if (!pending) return;
    setPending(null);
    // The Group could not be shown (for example, it is gone): nothing is placed.
    if (shownGroupId !== pending.groupId) return;
    useGroupTerminalStore.getState().prepare(pending.groupId, pending.command);
    const ui = useUIStore.getState();
    ui.setChatMobileSurface(pending.groupId, "messages");
    ui.setActiveTab(GROUP_TERMINAL_TAB);
  }, [pending, shownGroupId]);

  return open;
}
