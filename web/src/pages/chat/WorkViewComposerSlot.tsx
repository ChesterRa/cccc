import type { ReactNode } from "react";
import { getChatSession, useUIStore } from "../../stores/useUIStore";

/**
 * Holds the message composer below the work area. It stays mounted in both views, keeping
 * its draft, recipients and attachments; the terminals view hides it until it is asked for.
 * The marker names the view on screen.
 */
export function WorkViewComposerSlot({
  groupId,
  hidden = false,
  children,
}: {
  groupId: string;
  hidden?: boolean;
  children: ReactNode;
}) {
  const terminals = useUIStore(
    (state) => getChatSession(groupId, state.chatSessions).workView === "terminals",
  );
  return (
    <div
      className={hidden ? "hidden" : "contents"}
      data-work-view-composer={terminals ? "terminals" : "messages"}
      data-work-view-composer-hidden={hidden || undefined}
    >
      {children}
    </div>
  );
}
