import type { Actor, TerminalProgramStatus } from "../types";

export function preferLaterTerminalReport(
  incoming: TerminalProgramStatus | undefined,
  previous: TerminalProgramStatus | undefined,
): TerminalProgramStatus | undefined {
  if (incoming && previous && incoming.session_started_at === previous.session_started_at) {
    // An equal revision carries the same report, so keep its existing object.
    return previous.revision >= incoming.revision ? previous : incoming;
  }
  return incoming;
}

type ObservedTerminalActor = Pick<
  Actor,
  "running" | "effective_working_reason" | "terminal_program_status"
>;

export function isUnmanagedTerminalRunning(actor: ObservedTerminalActor): boolean {
  return actor.running === true && actor.effective_working_reason === "pty_running_state_unknown";
}

export function getTerminalProgramReport(actor: ObservedTerminalActor) {
  const status = actor.terminal_program_status;
  return isUnmanagedTerminalRunning(actor) && status?.state ? status : undefined;
}

/** A restart can update the terminal report before the next member snapshot. */
export function reportedStartupWait(actor: Actor) {
  const generation = actor.runtime_startup_input?.generation;
  const report = getTerminalProgramReport(actor);
  return generation && report?.session_started_at === generation && report.state === "blocked"
    ? report
    : undefined;
}

export function terminalProgramStatusLabelKey(report: TerminalProgramStatus): string {
  return `terminalReported.${report.waiting_for ?? report.state}`;
}
