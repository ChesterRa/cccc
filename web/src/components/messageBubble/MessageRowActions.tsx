import type { ReactNode } from "react";
import { MessageActions, type MessageActionsProps } from "./MessageActions";

type Actions = Omit<MessageActionsProps, "part">;

export function MessageHeadActions({ actions }: { actions: Actions }) {
  return (
    <>
      <MessageActions part="bar" {...actions} />
      <MessageActions part="menu" {...actions} />
    </>
  );
}

/** A message's delivery status sits under it; its actions are in its head. */
export function MessageRowFooter({ status }: { actions: Actions; status: ReactNode }) {
  return status;
}
