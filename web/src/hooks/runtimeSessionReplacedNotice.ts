import i18n from "../i18n";
import { useUIStore } from "../stores";
import { errorReadingMs } from "../stores/useUIStore";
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
 * The members a Group start left out, one line each, with why. The start reports them
 * whether the others run or nobody does.
 */
export function describeFailedActors(
  nameOf: (actorId: string) => string,
  reported: unknown,
): string {
  const failed =
    reported && typeof reported === "object"
      ? (reported as { failed_actors?: unknown }).failed_actors
      : undefined;
  const lines = (Array.isArray(failed) ? failed : []).flatMap((entry) => {
    const { actor_id: actorId, reason } = (entry && typeof entry === "object" ? entry : {}) as {
      actor_id?: unknown;
      reason?: unknown;
    };
    if (typeof actorId !== "string" || !actorId) return [];
    const name = nameOf(actorId);
    // The daemon's list is open: a reason this build has no words for is left out.
    const key = `layout:groupRun.notStartedReason.${String(reason)}`;
    return i18n.exists(key)
      ? i18n.t("layout:groupRun.notStarted", { name, reason: i18n.t(key) })
      : i18n.t("layout:groupRun.notStartedUnknown", { name });
  });
  if (!lines.length) return "";
  // Two texts, not plural forms: Chinese and Japanese have one form for every count.
  lines[lines.length - 1] += i18n.t(
    lines.length === 1 ? "layout:groupRun.notStartedHint" : "layout:groupRun.notStartedHintEach",
  );
  return lines.join("\n");
}

/**
 * A Group start reports in one notice the members that did not start, those it skipped
 * because their runtime is retired and each member whose start began a new conversation.
 */
export function noticeGroupStart(
  nameOf: (actorId: string) => string,
  result: unknown,
  /** The Group's name when another one is on screen. */
  elsewhere = "",
): void {
  if (!result || typeof result !== "object") return;
  const { runtime_sessions_replaced: replaced, skipped_retired_actor_ids: skipped } = result as {
    runtime_sessions_replaced?: unknown;
    skipped_retired_actor_ids?: unknown;
  };
  const notStarted = describeFailedActors(nameOf, result);
  const retired = Array.isArray(skipped)
    ? skipped.filter((id): id is string => typeof id === "string" && !!id).map(nameOf)
    : [];
  const rest = [
    retired.length ? i18n.t("layout:groupRun.retiredSkipped", { names: retired.join(", ") }) : "",
    ...(Array.isArray(replaced) ? replaced : []).map((entry) => {
      const actorId =
        entry && typeof entry === "object" ? (entry as { actor_id?: unknown }).actor_id : "";
      return typeof actorId === "string" && actorId ? describe(nameOf(actorId), entry) : "";
    }),
  ]
    .filter(Boolean)
    .join(" ");
  const reported = [notStarted, rest].filter(Boolean).join("\n");
  if (!reported) return;
  const message = elsewhere ? `${elsewhere}: ${reported}` : reported;
  // Someone is missing: leave as long to read it as an error of this length gets.
  const durationMs = notStarted ? errorReadingMs(message) : undefined;
  useUIStore.getState().showNotice({ message, durationMs });
}
