import { isWebModelRuntime, type Actor } from "../types";
import { getTerminalProgramReport } from "./terminalProgramStatus";

export function localMember(actor: Actor): boolean {
  return (
    !actor.internal_kind &&
    !actor.external_session_id &&
    !actor.external_session_kind &&
    actor.runtime_state_source !== "external_session" &&
    !isWebModelRuntime(actor.runtime) &&
    !isWebModelRuntime(actor.effective_runtime)
  );
}

export function localRuntime(actor: Actor): boolean {
  return actor.running === true && localMember(actor);
}

/** The message mark and the Group list share this test. */
export function reportsError(actor: Actor): boolean {
  return (
    localRuntime(actor) &&
    !actor.runtime_confirmation_required &&
    (actor.effective_working_state === "error" ||
      getTerminalProgramReport(actor)?.state === "error")
  );
}

/** How many of these members a Group's row counts; a disabled one may still be stopping. */
export function countReportedErrors(actors: readonly Actor[]): number {
  return actors.filter((actor) => actor.enabled !== false && reportsError(actor)).length;
}
