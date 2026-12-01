import {
  isRetiredRuntime,
  isWebModelRuntime,
  supportsAcpMode,
  type RuntimeInfo,
  type RuntimeMode,
} from "../types";
import type { GroupState } from "../stores/groupStoreTypes";

export function runtimeDetectionKey(
  runtime: string,
  info: RuntimeInfo | undefined,
  status: GroupState["runtimeDetectionStatus"],
  mode: RuntimeMode = "default",
): string {
  if (isRetiredRuntime(runtime)) return "retired";
  if (isWebModelRuntime(runtime)) return "web";
  if (runtime === "custom") return "custom";
  if (status === "idle" || status === "loading") return "checking";
  if (status === "error") return "failed";
  const available = supportsAcpMode(runtime)
    ? (info?.mode_availability?.[mode] ?? (mode === "default" ? info?.available : undefined))
    : info?.available;
  if (available === undefined) return "unknown";
  return available ? "detected" : "missing";
}
