import {
  chetProgramProblem,
  isHermesStartProblemCode,
  type ChetProgramProblem,
  type HermesStartProblemCode,
} from "../../services/api/chet";

type Translate = (key: string, options?: Record<string, unknown>) => string;

/** What became of the Chet that ran before a switch or restart failed, as the host reports it. */
export type ChetPreviousRuntimeStatus = "unchanged" | "restored" | "stopped" | "none";

function previousRuntimeStatus(details: unknown): ChetPreviousRuntimeStatus | null {
  const value =
    details && typeof details === "object"
      ? (details as Record<string, unknown>).previous_runtime_status
      : undefined;
  return value === "unchanged" || value === "restored" || value === "stopped" || value === "none"
    ? value
    : null;
}

/** Why Hermes could not start for Chet and what the user can do next. */
export function chetHermesProblemText(t: Translate, code: HermesStartProblemCode): string {
  return t(`modals:chet.hermes.${code}`);
}

/** What is wrong with the program Chet starts and what the user can do next. */
export function chetProgramProblemText(t: Translate, problem: ChetProgramProblem): string {
  const { code, ...versions } = problem;
  return t(`modals:chet.program.${code}`, versions);
}

/**
 * A failed settings save or restart whose code names a known start problem: what runs now first,
 * then the problem on its own line. Null for any other code.
 */
export function chetStartFailureText(t: Translate, code: string, details: unknown): string | null {
  const program = chetProgramProblem(code, details);
  const problem = isHermesStartProblemCode(code)
    ? chetHermesProblemText(t, code)
    : program && chetProgramProblemText(t, program);
  if (!problem) return null;
  const status = previousRuntimeStatus(details);
  return status && status !== "none"
    ? t("modals:chet.previousAndProblem", {
        problem,
        previous: t(`modals:chet.previousRuntime.${status}`),
      })
    : problem;
}
