import {
  SUPPORTED_RUNTIMES,
  isWebModelRuntime,
  type RuntimeInfo,
  type SupportedRuntime,
} from "../types";

/**
 * The runtime a new member's form should show: the current one when it is installed, else the
 * first installed command-line runtime, so that someone with only Claude Code does not land on a
 * disabled Add. Null when none is.
 *
 * Availability alone does not say what the reader installed: web models and custom commands are
 * always available, and DeepSeek is available wherever CCCC can install its harness. Qoder is a
 * preview that requires an explicit choice.
 */
export function installedRuntimeFor(
  current: SupportedRuntime,
  runtimes: RuntimeInfo[],
): SupportedRuntime | null {
  const installed = (name: string) => runtimes.some((item) => item.name === name && item.available);
  if (installed(current)) return current;
  return (
    SUPPORTED_RUNTIMES.find(
      (name) =>
        name !== "custom" &&
        name !== "deepseek" &&
        name !== "qoder" &&
        name !== "vibe" &&
        !isWebModelRuntime(name) &&
        installed(name),
    ) ?? null
  );
}
