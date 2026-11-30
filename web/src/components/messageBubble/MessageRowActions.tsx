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
