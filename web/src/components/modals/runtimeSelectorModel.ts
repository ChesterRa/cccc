import type { GroupState } from "../../stores/groupStoreTypes";
import { RUNTIME_INFO, SUPPORTED_RUNTIMES, isRetiredRuntime, type RuntimeInfo } from "../../types";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { detectsModesSeparately } from "../../utils/runtimeModes";

/**
 * Options for the runtime picker: detected first, then the not-detected group, by name inside each, Custom last.
 * A retired current value comes first and cannot be chosen again, so the picker never shows blank.
 */
export function runtimeSelectorItems({
  value,
  runtimes,
  status,
  allowedRuntimes,
  allowUndetected,
  notDetectedGroup,
  detectionLabel,
}: {
  value?: string;
  runtimes: readonly RuntimeInfo[];
  status: GroupState["runtimeDetectionStatus"];
  allowedRuntimes?: readonly string[];
  allowUndetected: boolean;
  notDetectedGroup: string;
  detectionLabel: (key: string) => string;
}) {
  const items = SUPPORTED_RUNTIMES.filter(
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
        disabled: !allowUndetected && missing,
      };
    })
    .sort(byDetectionThenName);
  if (!value || !isRetiredRuntime(value)) return items;
  return [
    {
      value,
      label: RUNTIME_INFO[value]?.label || value,
      description: detectionLabel("retiredOption"),
      group: undefined,
      disabled: true,
    },
    ...items,
  ];
}

type PickerItem = { value: string; label: string; group?: string };

/** Detected first, then the not-detected group, by name inside each, Custom last. */
function byDetectionThenName(left: PickerItem, right: PickerItem): number {
  return (
    Number(Boolean(left.group)) - Number(Boolean(right.group)) ||
    Number(left.value === "custom") - Number(right.value === "custom") ||
    left.label.localeCompare(right.label, undefined, { sensitivity: "base" })
  );
}

/**
 * The same order for Chet and the Voice Secretary, whose list has its own labels. They run a
 * runtime with separate modes in its ACP mode. An undetected runtime can still be chosen: its
 * command may be set by hand.
 */
export function groupUndetected(
  items: readonly PickerItem[],
  runtimes: readonly RuntimeInfo[],
  status: GroupState["runtimeDetectionStatus"],
  notDetectedGroup: string,
): PickerItem[] {
  return items
    .map((item) => {
      const info = runtimes.find((runtime) => runtime.name === item.value);
      const mode = detectsModesSeparately(item.value) ? "acp" : "default";
      const missing = runtimeDetectionKey(item.value, info, status, mode) === "missing";
      return missing ? { ...item, group: notDetectedGroup } : item;
    })
    .sort(byDetectionThenName);
}
