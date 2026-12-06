import type { HostStatusPayload } from "../../services/api/hostStatus";

/** A host reading with every figure checked: a value the daemon did not give is null. */
export type HostReading = {
  sampledAt: string | null;
  environment: string | null;
  memoryTotal: number | null;
  memoryAvailable: number | null;
  /** How the daemon judged available memory, such as "macos_free_inactive" for an estimate. */
  memoryBasis: string | null;
  swapTotal: number | null;
  swapUsed: number | null;
  limit: { bytes: number; headroomEstimate: number | null; scope: string | null } | null;
  cpuCount: number | null;
  cpuBusy: number | null;
  load1: number | null;
  /** Space on the file system that holds the CCCC data directory. */
  diskTotal: number | null;
  diskAvailable: number | null;
};

const count = (value: unknown): number | null =>
  typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : null;
const text = (value: unknown): string | null =>
  typeof value === "string" && value.trim() ? value.trim() : null;

export function parseHostReading(payload: HostStatusPayload | null | undefined): HostReading {
  const memory = payload?.memory ?? null;
  const swap = payload?.swap ?? null;
  const cgroup = payload?.cgroup ?? null;
  const cpu = payload?.cpu ?? null;
  const disk = payload?.disk ?? null;
  const limitBytes = count(cgroup?.limit_bytes);
  const busy = count(cpu?.busy_percent);
  return {
    sampledAt: text(payload?.sampled_at),
    environment: text(payload?.environment),
    memoryTotal: count(memory?.total_bytes),
    memoryAvailable: count(memory?.available_bytes),
    memoryBasis: text(memory?.basis),
    swapTotal: count(swap?.total_bytes),
    swapUsed: count(swap?.used_bytes),
    limit: limitBytes
      ? {
          bytes: limitBytes,
          headroomEstimate: count(cgroup?.headroom_estimate_bytes),
          scope: text(cgroup?.scope),
        }
      : null,
    cpuCount: count(cpu?.logical_count),
    cpuBusy: busy === null ? null : Math.min(busy, 100),
    load1: count(payload?.load?.one),
    diskTotal: count(disk?.total_bytes),
    diskAvailable: count(disk?.available_bytes),
  };
}

const TIB = 1024 ** 4;
const GIB = 1024 ** 3;
const MIB = 1024 ** 2;

/** Bytes in binary units, as system monitors show them: "6.4 GiB", "512 MiB", "3.6 TiB". */
export function formatBytes(bytes: number, locale: string): string {
  const [unit, size] = bytes >= TIB ? ["TiB", TIB] : bytes >= GIB ? ["GiB", GIB] : ["MiB", MIB];
  const value = bytes / size;
  const digits = unit !== "MiB" && value < 100 ? 1 : 0;
  return `${new Intl.NumberFormat(locale, { maximumFractionDigits: digits, minimumFractionDigits: digits }).format(value)} ${unit}`;
}

export function formatPercent(value: number, locale: string): string {
  return new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 0 }).format(
    value / 100,
  );
}

export function formatLoad(value: number, locale: string): string {
  return new Intl.NumberFormat(locale, {
    maximumFractionDigits: 2,
    minimumFractionDigits: 2,
  }).format(value);
}
