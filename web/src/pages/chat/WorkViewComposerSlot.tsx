import type { ReactNode } from "react";
import { getChatSession, useUIStore } from "../../stores/useUIStore";

/**
 * Holds the message composer below the work area. It stays mounted and usable in both
 * views, keeping its draft, recipients and attachments; in the terminals view the composer
 * itself collapses to one row until it is used. The marker names the view on screen.
 */
export function WorkViewComposerSlot({
  groupId,
  children,
}: {
  groupId: string;
  children: ReactNode;
}) {
  const terminals = useUIStore(
    (state) => getChatSession(groupId, state.chatSessions).workView === "terminals",
  );
  return (
    <div className="contents" data-work-view-composer={terminals ? "terminals" : "messages"}>
      {children}
    </div>
  );
}
