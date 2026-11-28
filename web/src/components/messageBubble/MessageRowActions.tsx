import type { ReactNode } from "react";
import { MessageActions, type MessageActionsProps } from "./MessageActions";

type Actions = Omit<MessageActionsProps, "part">;

/** A message's head carries no actions: they sit in its footer (MessageRowFooter). */
export function MessageHeadActions(_: { actions: Actions }) {
  return null;
}

/** Actions and delivery status share the footer under a message. */
export function MessageRowFooter({ actions, status }: { actions: Actions; status: ReactNode }) {
  const fromReader = actions.event.by === "user" && !actions.readOnly;
  return (
    <div className="preview-message-footer" data-reader={fromReader || undefined}>
      <div className="preview-message-actions">
        <MessageActions part="bar" {...actions} />
        <MessageActions part="menu" {...actions} />
      </div>
      <div className="preview-message-status">{status}</div>
    </div>
  );
}
