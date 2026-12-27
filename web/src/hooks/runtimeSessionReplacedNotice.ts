import i18n from "../i18n";
import { useUIStore } from "../stores";
import { errorReadingMs, type ErrorOrigin, type UINotice } from "../stores/useUIStore";
import type { ActorRuntimeActionResult } from "../services/api/actors";
import { SESSION_REPLACED_REASONS } from "../components/AgentTab.model";
import { formatDaemonError } from "../utils/daemonErrorText";

/** Written out whole, so that the check of our links into the docs finds them. */
const UPDATE_GUIDE = "https://chesterra.github.io/cccc/guide/getting-started/#update-your-cli";
const UPDATE_GUIDE_ZH =
  "https://chesterra.github.io/cccc/guide/getting-started/index-zh#update-your-cli";
const OUTDATED = "command_outdated";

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

/** The members a start left out: a Group start lists them in its result or its error, the start
 * of one member in its error. */
function failedActors(reported: unknown): { actorId: string; reason: string }[] {
  const failed =
    reported && typeof reported === "object"
      ? (reported as { failed_actors?: unknown }).failed_actors
      : undefined;
  return (Array.isArray(failed) ? failed : []).flatMap((entry) => {
    const { actor_id: actorId, reason } = (entry && typeof entry === "object" ? entry : {}) as {
      actor_id?: unknown;
      reason?: unknown;
    };
    return typeof actorId === "string" && actorId ? [{ actorId, reason: String(reason) }] : [];
  });
}

/**
 * The members a Group start left out, one line each, with why. The start reports them
 * whether the others run or nobody does.
 */
export function describeFailedActors(
  nameOf: (actorId: string) => string,
  reported: unknown,
): string {
  const failed = failedActors(reported);
  const lines = failed.map(({ actorId, reason }) => {
    const name = nameOf(actorId);
    // The daemon's list is open: a reason this build has no words for is left out.
    const key = `layout:groupRun.notStartedReason.${reason}`;
    return i18n.exists(key)
      ? i18n.t("layout:groupRun.notStarted", { name, reason: i18n.t(key) })
      : i18n.t("layout:groupRun.notStartedUnknown", { name });
  });
  // An outdated CLI is the whole reason; for the others the member's own start says more.
  const unexplained = failed.filter(({ reason }) => reason !== OUTDATED).length;
  // Two texts, not plural forms: Chinese and Japanese have one form for every count.
  if (unexplained)
    lines[lines.length - 1] += i18n.t(
      lines.length === 1 ? "layout:groupRun.notStartedHint" : "layout:groupRun.notStartedHintEach",
    );
  return lines.join("\n");
}

let outdated: { groupId: string; actorIds: string[]; notice: UINotice } | null = null;

/** Another start answers anew for its members, so what an earlier one said about them goes. */
export function closeOutdatedNotice(groupId: string, actorId?: string): void {
  if (outdated?.groupId !== groupId || (actorId && !outdated.actorIds.includes(actorId))) return;
  useUIStore.getState().dismissNotice(outdated.notice);
  outdated = null;
}

/**
 * Shows a message about members whose CLI is too old with a key to the guide's way of updating
 * it, until it is closed. False when that kept nobody from starting.
 */
export function noticeOutdatedCli(groupId: string, message: string, reported: unknown): boolean {
  const failed = failedActors(reported);
  if (!failed.some(({ reason }) => reason === OUTDATED)) return false;
  const notice: UINotice = {
    message,
    actionLabel: i18n.t("layout:groupRun.howToUpdate"),
    onAction: () =>
      window.open(
        i18n.language.startsWith("zh") ? UPDATE_GUIDE_ZH : UPDATE_GUIDE,
        "_blank",
        "noopener,noreferrer",
      ),
  };
  // It names everyone who did not start, so the next try of any of them outdates it.
  outdated = { groupId, actorIds: failed.map(({ actorId }) => actorId), notice };
  useUIStore.getState().showNotice(notice);
  return true;
}

/** The same for the start of one member, after what the action did before it, if anything. */
export function noticeOutdatedMember(
  groupId: string,
  name: string,
  error: Parameters<typeof formatDaemonError>[0],
  done = "",
): boolean {
  const message = [done, describeFailedActors(() => name, error?.details)]
    .filter(Boolean)
    .join("\n");
  return noticeOutdatedCli(groupId, message, error?.details);
}

/** Why one member did not start. */
export function showStartError(
  groupId: string,
  name: string,
  error: Parameters<typeof formatDaemonError>[0],
  origin?: ErrorOrigin,
): void {
  if (!noticeOutdatedMember(groupId, name, error))
    useUIStore.getState().showError(formatDaemonError(error), origin);
}

/**
 * A Group start reports in one notice the members that did not start, those it skipped
 * because their runtime is retired and each member whose start began a new conversation.
 */
export function noticeGroupStart(
  groupId: string,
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
  if (noticeOutdatedCli(groupId, message, result)) return;
  // Someone is missing: leave as long to read it as an error of this length gets.
  const durationMs = notStarted ? errorReadingMs(message) : undefined;
  useUIStore.getState().showNotice({ message, durationMs });
}
