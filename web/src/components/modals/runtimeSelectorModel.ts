import type { GroupState } from "../../stores/groupStoreTypes";
import { RUNTIME_INFO, SUPPORTED_RUNTIMES, type RuntimeInfo } from "../../types";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { detectsModesSeparately } from "../../utils/runtimeModes";

/** Options for the runtime picker: detected first, then the not-detected group, by name inside each, Custom last. */
export function runtimeSelectorItems({
  runtimes,
  status,
  allowedRuntimes,
  allowUndetected,
  notDetectedGroup,
  detectionLabel,
}: {
  runtimes: readonly RuntimeInfo[];
  status: GroupState["runtimeDetectionStatus"];
  allowedRuntimes?: readonly string[];
  allowUndetected: boolean;
  notDetectedGroup: string;
  detectionLabel: (key: string) => string;
}) {
  return SUPPORTED_RUNTIMES.filter(
    (runtime) => !allowedRuntimes || allowedRuntimes.includes(runtime),
  )
    .map((runtime) => {
      const info = runtimes.find((item) => item.name === runtime);
      const key = runtimeDetectionKey(runtime, info, status);
      const acp = detectsModesSeparately(runtime)
        ? runtimeDetectionKey(runtime, info, status, "acp")
        : null;
      const missing = key === "missing" && (acp === null || acp === "missing");
      const description =
        acp !== null
          ? `TUI: ${detectionLabel(key)} · ACP: ${detectionLabel(acp)}`
          : key === "failed" || key === "unknown"
            ? detectionLabel(key)
            : undefined;
      return {
        value: runtime,
        label:
          runtime === "pi"
            ? `${RUNTIME_INFO[runtime].label} (RPC)`
            : RUNTIME_INFO[runtime]?.label || runtime,
        description,
        group: missing ? notDetectedGroup : undefined,
        disabled: !allowUndetected && runtime !== "antigravity" && missing,
      };
    })
    .sort(
      (left, right) =>
        Number(Boolean(left.group)) - Number(Boolean(right.group)) ||
        Number(left.value === "custom") - Number(right.value === "custom") ||
        left.label.localeCompare(right.label, undefined, { sensitivity: "base" }),
    );
}
