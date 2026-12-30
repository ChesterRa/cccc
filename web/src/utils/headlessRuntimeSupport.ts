export type ActorRunner = "pty" | "headless";

type RunnerSource =
  | { runner?: unknown; runner_effective?: unknown; runtime_state_source?: unknown }
  | null
  | undefined;

export function normalizeActorRunner(runner: unknown): ActorRunner {
  return String(runner || "")
    .trim()
    .toLowerCase() === "headless"
    ? "headless"
    : "pty";
}

export function getEffectiveActorRunner(actor: RunnerSource): ActorRunner {
  if (!actor) return "pty";
  return normalizeActorRunner(actor.runner_effective || actor.runner || "pty");
}

type RuntimeSource =
  | { running?: unknown; runtime?: unknown; effective_runtime?: unknown }
  | null
  | undefined;

/**
 * The runtime of the process running now. Saving another runtime without a
 * restart leaves the old process in place, so the saved one names only the
 * next start. Without an observed running process this is the saved runtime.
 */
export function getRunningActorRuntime(actor: RuntimeSource): string {
  if (!actor) return "";
  const saved = String(actor.runtime || "").trim();
  if (actor.running !== true) return saved;
  return String(actor.effective_runtime || "").trim() || saved;
}

/** The saved runtime a restart would start when another one is running now; else "". */
export function getNextStartActorRuntime(actor: RuntimeSource): string {
  if (!actor) return "";
  const saved = String(actor.runtime || "").trim();
  return saved && getRunningActorRuntime(actor) !== saved ? saved : "";
}

export function isHeadlessActorRunner(actor: RunnerSource): boolean {
  return getEffectiveActorRunner(actor) === "headless";
}

export function hasManagedRuntimeOutput(actor: RunnerSource): boolean {
  if (!actor) return false;
  const source = String(actor.runtime_state_source || "")
    .trim()
    .toLowerCase();
  if (source === "external_session") return false;
  return isHeadlessActorRunner(actor) || source === "managed_session" || source === "app_server";
}

export function hasManagedRuntimeControls(actor: RunnerSource): boolean {
  return (
    isHeadlessActorRunner(actor) &&
    ["managed_session", "app_server"].includes(
      String(actor?.runtime_state_source || "")
        .trim()
        .toLowerCase(),
    )
  );
}
