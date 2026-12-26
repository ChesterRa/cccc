import { useTranslation } from "react-i18next";
import { useStartupInputWaiting } from "../../hooks/useStartupInputWaiting";
import type { Actor } from "../../types";
import { runtimeConfirmationKeys } from "../../utils/runtimeConfirmationKeys";

function Notice({
  groupId,
  actor,
  onOpen,
}: {
  groupId: string;
  actor: Actor;
  onOpen: (actorId: string) => void;
}) {
  const { t } = useTranslation("chat");
  const starting = useStartupInputWaiting(groupId, actor);
  if (!actor.running || (!actor.runtime_confirmation_required && !starting)) return null;
  const label = actor.title || actor.id;
  const keys = runtimeConfirmationKeys(actor.effective_runtime || actor.runtime);
  return (
    <button
      type="button"
      className="flex min-h-[44px] w-full items-center rounded-xl border px-3 text-left text-xs pointer-fine:min-h-9"
      data-status-tone="warning"
      data-member-terminal={actor.id}
      onClick={() => onOpen(actor.id)}
    >
      {actor.runtime_confirmation_required
        ? t(`actors:${keys.required}`, { label })
        : t("memberTerminalNotReady", { label })}
    </button>
  );
}

/** Before the first message there is no message to mark, so a member that needs its terminal
 *  says so in the empty chat. */
export function MemberTerminalNotices({
  groupId,
  actors,
  onOpen,
}: {
  groupId: string;
  actors: readonly Actor[];
  onOpen: (actorId: string) => void;
}) {
  return actors.map((actor) => (
    <Notice key={actor.id} groupId={groupId} actor={actor} onOpen={onOpen} />
  ));
}
