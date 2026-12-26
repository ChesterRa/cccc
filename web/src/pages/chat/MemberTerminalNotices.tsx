import { useTranslation } from "react-i18next";
import { useStartupInputWaiting } from "../../hooks/useStartupInputWaiting";
import type { Actor } from "../../types";
import { runtimeConfirmationKeys } from "../../utils/runtimeConfirmationKeys";
import { reportedStartupWait } from "../../utils/terminalProgramStatus";

const waitLabels = {
  permission: "memberTerminalPermission",
  auth: "memberTerminalAuth",
  question: "memberTerminalQuestion",
  blocked: "memberTerminalInput",
} as const;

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
  const report = reportedStartupWait(actor);
  if (!actor.running || (!actor.runtime_confirmation_required && !report && !starting)) return null;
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
        : t(report ? waitLabels[report.waiting_for ?? "blocked"] : "memberTerminalNotReady", {
            label,
          })}
    </button>
  );
}

/** Used in the empty chat and, for reported startup waits, next to the members. */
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
