import type { TerminalProgramStatus } from "../types";
import { getTerminalProgramReport, isUnmanagedTerminalRunning } from "./terminalProgramStatus";

const ESC = String.fromCharCode(27);
const BEL = String.fromCharCode(7);
const ANSI_ESCAPE_RE = new RegExp(
  `${ESC}(?:[@-Z\\\\-_]|\\[[0-?]*[ -/]*[@-~]|\\][^${BEL}]*(?:${BEL}|${ESC}\\\\))`,
  "g",
);

function stripAnsi(text: string): string {
  return text.replace(ANSI_ESCAPE_RE, "").replace(/\r/g, "");
}

function stripControlChars(text: string): string {
  let out = "";
  for (const ch of String(text || "")) {
    const code = ch.charCodeAt(0);
    if ((code >= 0 && code <= 8) || (code >= 11 && code <= 31) || code === 127) {
      continue;
    }
    out += ch;
  }
  return out;
}

export function stripTerminalWorkingBanners(text: string): string {
  const stripped = String(text || "")
    .split(/\r\n|\r|\n/)
    .filter((line) => !isTerminalWorkingBannerLine(line))
    .join("\n");
  return stripped.trim() ? stripped : "";
}

export function stripInactiveTerminalWorkingBanners(text: string, _workingState?: string): string {
  return stripTerminalWorkingBanners(text);
}

function isTerminalWorkingBannerLine(line: string): boolean {
  return /^\s*[◦·•]\s*(?:�\s*)?Working\b.*$/i.test(
    stripControlChars(stripAnsi(String(line || ""))),
  );
}

export type ActorWorkingStateInput = {
  running?: boolean;
  effective_working_state?: string;
  effective_working_reason?: string;
  terminal_program_status?: TerminalProgramStatus;
};

/** Display state of an agent the daemon could not observe at all, because the process that
 * holds it was unavailable. Unlike the daemon's "unknown" turn state of a running agent, it
 * says neither running nor stopped. */
export const UNOBSERVABLE_WORKING_STATE = "unobservable";

export function isRuntimeUnobservable(actor: { effective_working_reason?: string }): boolean {
  return String(actor.effective_working_reason || "").trim() === "runtime_owner_unavailable";
}

export function getActorDisplayWorkingState(actor: ActorWorkingStateInput): string {
  const backendState =
    String(actor.effective_working_state || "")
      .trim()
      .toLowerCase() || "idle";
  if (isRuntimeUnobservable(actor)) return UNOBSERVABLE_WORKING_STATE;

  const report = getTerminalProgramReport(actor);
  if (report?.state) {
    if (report.state === "blocked") return "waiting";
    return report.state === "done" ? "idle" : report.state;
  }

  // A running terminal that reports nothing gives no evidence of a turn: its output can be a
  // clock, a spinner or a replayed screen, and the daemon cannot tell whether it waits either.
  // Like the daemon's unknown turn of a running headless agent, it is shown only as running,
  // the same on every device.
  if (isUnmanagedTerminalRunning(actor)) return "unknown";
  return backendState;
}
