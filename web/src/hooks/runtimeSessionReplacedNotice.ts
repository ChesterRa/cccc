import i18n from "../i18n";
import { useUIStore } from "../stores";
import type { ActorRuntimeActionResult } from "../services/api/actors";
import { SESSION_REPLACED_REASONS } from "../components/AgentTab.model";

type Replaced = NonNullable<ActorRuntimeActionResult["runtime_session_replaced"]>;

function describe(name: string, replaced: unknown): string {
  if (!replaced || typeof replaced !== "object") return "";
  const reported = Array.isArray((replaced as Replaced).reasons)
    ? (replaced as Replaced).reasons
    : [];
  // The daemon's list is open: a reason this build has no words for is left out.
  const reasons = SESSION_REPLACED_REASONS.filter((reason) => reported.includes(reason));
  const parts = [i18n.t("actors:runtimeSessionReplacedNow", { name })];
  if (reasons.length) {
    parts.push(
      i18n.t("actors:runtimeSessionReplacedReasons", {
        reasons: reasons
          .map((reason) => i18n.t(`actors:runtimeSessionReplacedReason.${reason}`))
          .join(i18n.t("actors:runtimeSessionReplacedReasonSeparator")),
      }),
    );
  }
  return parts.join(" ");
}

/** A start that began a new conversation instead of the saved one says so once, at the action. */
export function noticeRuntimeSessionReplaced(name: string, result: unknown): void {
  if (!result || typeof result !== "object") return;
  const message = describe(name, (result as ActorRuntimeActionResult).runtime_session_replaced);
  if (message) useUIStore.getState().showNotice({ message });
}

/**
 * A Group start reports in one notice the members it skipped because their runtime is
 * retired and each member whose start began a new conversation.
 */
export function noticeGroupStart(nameOf: (actorId: string) => string, result: unknown): void {
  if (!result || typeof result !== "object") return;
  const { runtime_sessions_replaced: replaced, skipped_retired_actor_ids: skipped } = result as {
    runtime_sessions_replaced?: unknown;
    skipped_retired_actor_ids?: unknown;
  };
  const retired = Array.isArray(skipped)
    ? skipped.filter((id): id is string => typeof id === "string" && !!id).map(nameOf)
    : [];
  const message = [
    retired.length ? i18n.t("layout:groupRun.retiredSkipped", { names: retired.join(", ") }) : "",
    ...(Array.isArray(replaced) ? replaced : []).map((entry) => {
      const actorId =
        entry && typeof entry === "object" ? (entry as { actor_id?: unknown }).actor_id : "";
      return typeof actorId === "string" && actorId ? describe(nameOf(actorId), entry) : "";
    }),
  ]
    .filter(Boolean)
    .join(" ");
  if (message) useUIStore.getState().showNotice({ message });
}
