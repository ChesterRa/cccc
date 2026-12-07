import { describe, expect, it } from "vite-plus/test";
import { formatBytes, formatLoad, formatPercent, parseHostReading } from "./hostStatusReading";

const GIB = 1024 ** 3;

describe("host reading", () => {
  it("keeps the figures the daemon gave and nulls what it did not", () => {
    const reading = parseHostReading({
      sampled_at: "2026-12-06T16:20:00Z",
      platform: "linux",
      environment: "wsl",
      memory: { total_bytes: 64 * GIB, available_bytes: 6.4 * GIB, basis: "linux_mem_available" },
      swap: { total_bytes: 16 * GIB, used_bytes: 7 * GIB },
      cgroup: null,
      cpu: { logical_count: 16, busy_percent: 23.4, window_ms: 250 },
      load: { one: 1.3, five: 0.9, fifteen: 1.4 },
      disk: { total_bytes: 1007 * GIB, available_bytes: 47 * GIB },
    });
    expect(reading).toEqual({
      sampledAt: "2026-12-06T16:20:00Z",
      environment: "wsl",
      memoryTotal: 64 * GIB,
      memoryAvailable: 6.4 * GIB,
      memoryBasis: "linux_mem_available",
      swapTotal: 16 * GIB,
      swapUsed: 7 * GIB,
      limit: null,
      cpuCount: 16,
      cpuBusy: 23.4,
      load1: 1.3,
      diskTotal: 1007 * GIB,
      diskAvailable: 47 * GIB,
    });
  });

  it("never turns a missing or broken figure into zero", () => {
    const reading = parseHostReading({
      memory: { total_bytes: -1, available_bytes: Number.NaN },
      cpu: { logical_count: null, busy_percent: null, window_ms: null },
      load: null,
    });
    expect(reading.memoryTotal).toBeNull();
    expect(reading.memoryAvailable).toBeNull();
    expect(reading.cpuBusy).toBeNull();
    expect(reading.load1).toBeNull();
    expect(reading.diskAvailable).toBeNull();
    expect(
      parseHostReading({ disk: { total_bytes: 10, available_bytes: -1 } }).diskAvailable,
    ).toBeNull();
    expect(parseHostReading(null).memoryAvailable).toBeNull();
  });

  it("keeps a limit only when the daemon names a finite one, and caps CPU at 100%", () => {
    const limited = parseHostReading({
      cgroup: {
        limit_bytes: 16 * GIB,
        usage_bytes: 15.8 * GIB,
        inactive_file_bytes: 0,
        headroom_estimate_bytes: 0.2 * GIB,
        scope: "process",
      },
      cpu: { busy_percent: 100.4 },
    });
    expect(limited.limit).toEqual({
      bytes: 16 * GIB,
      headroomEstimate: 0.2 * GIB,
      scope: "process",
    });
    expect(limited.cpuBusy).toBe(100);
    expect(parseHostReading({ cgroup: { limit_bytes: null } }).limit).toBeNull();
  });

  it("shows sizes in binary units and CPU as a whole percent", () => {
    expect(formatBytes(6.4 * GIB, "en")).toBe("6.4 GiB");
    expect(formatBytes(512 * 1024 ** 2, "en")).toBe("512 MiB");
    expect(formatBytes(128 * GIB, "en")).toBe("128 GiB");
    expect(formatBytes(1007 * GIB, "en")).toBe("1,007 GiB");
    expect(formatBytes(3.6 * 1024 * GIB, "en")).toBe("3.6 TiB");
    expect(formatPercent(23.4, "en")).toBe("23%");
    expect(formatLoad(1.3, "en")).toBe("1.30");
  });
});
