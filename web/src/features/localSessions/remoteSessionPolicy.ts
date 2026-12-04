import type { DeviceSessionSource, LocalSessionSource } from "../../types";

export function isDeviceSessionSource(source: LocalSessionSource): source is DeviceSessionSource {
  return source.source_kind === "device";
}
