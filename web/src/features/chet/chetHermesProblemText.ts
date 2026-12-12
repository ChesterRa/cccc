import { isHermesStartProblemCode, type HermesStartProblemCode } from "../../services/api/chet";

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

/**
 * A failed settings save or restart whose code names a Hermes case: what runs now first, then
 * the case on its own line. Null for any other code.
 */
export function chetHermesFailureText(t: Translate, code: string, details: unknown): string | null {
  if (!isHermesStartProblemCode(code)) return null;
  const status = previousRuntimeStatus(details);
  const problem = chetHermesProblemText(t, code);
  return status && status !== "none"
    ? t("modals:chet.hermesFailure", {
        problem,
        previous: t(`modals:chet.previousRuntime.${status}`),
      })
    : problem;
}
