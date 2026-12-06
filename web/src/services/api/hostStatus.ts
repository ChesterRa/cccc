import { apiJson } from "./base";

/**
 * One reading of the computer that runs the CCCC daemon, as the daemon's `host_status`
 * operation returns it. A figure the platform does not report is null, never zero.
 */
export type HostStatusPayload = {
  sampled_at?: string | null;
  platform?: string | null;
  /** Where the figures come from, such as the host itself or a WSL 2 virtual machine. */
  environment?: string | null;
  memory?: {
    total_bytes?: number | null;
    available_bytes?: number | null;
    basis?: string | null;
  } | null;
  swap?: { total_bytes?: number | null; used_bytes?: number | null } | null;
  /** The tightest memory limit the daemon can see above itself, when one is set. */
  cgroup?: {
    limit_bytes?: number | null;
    usage_bytes?: number | null;
    inactive_file_bytes?: number | null;
    headroom_estimate_bytes?: number | null;
    scope?: string | null;
  } | null;
  cpu?: {
    logical_count?: number | null;
    busy_percent?: number | null;
    window_ms?: number | null;
  } | null;
  load?: { one?: number | null; five?: number | null; fifteen?: number | null } | null;
  /** The file system that holds the CCCC data directory, not every disk of the computer. */
  disk?: { total_bytes?: number | null; available_bytes?: number | null } | null;
};

export function fetchHostStatus(init?: RequestInit) {
  return apiJson<HostStatusPayload>("/api/v1/host-status", { ...init, cache: "no-store" });
}
