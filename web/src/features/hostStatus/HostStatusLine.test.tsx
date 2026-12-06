// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

const { fetchHostStatus } = vi.hoisted(() => ({ fetchHostStatus: vi.fn() }));
vi.mock("../../services/api/hostStatus", () => ({ fetchHostStatus }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string>) =>
      values ? `${key}(${Object.values(values).join("|")})` : key,
    i18n: { language: "en", resolvedLanguage: "en" },
  }),
}));

import { HostStatusLine } from "./HostStatusLine";
import { resetHostStatusForTests } from "./useHostStatus";
import { resetStatusBarPrefsForTests, setStatusBarItem } from "./statusBarPrefs";

const GIB = 1024 ** 3;
const reading = {
  ok: true,
  result: {
    sampled_at: "2026-12-06T16:20:00Z",
    environment: "wsl",
    memory: { total_bytes: 62.8 * GIB, available_bytes: 6.4 * GIB },
    cpu: { logical_count: 16, busy_percent: 23 },
    load: { one: 1.3, five: 1, fifteen: 1 },
    disk: { total_bytes: 1007 * GIB, available_bytes: 47 * GIB },
  },
};
const pause = () => new Promise((resolve) => setTimeout(resolve, 20));

describe("host status readings", () => {
  let container: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    fetchHostStatus.mockReset();
    container = document.createElement("div");
    document.body.append(container);
    root = createRoot(container);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    container.remove();
    document.body.innerHTML = "";
    window.localStorage.clear();
    resetHostStatusForTests();
    resetStatusBarPrefsForTests();
  });

  async function show(node: React.ReactNode) {
    await act(async () => {
      root.render(node);
      await pause();
    });
  }

  const rows = () =>
    Array.from(container.querySelectorAll<HTMLElement>("[data-host-status-item]")).map((row) => [
      row.dataset.hostStatusItem,
      ...Array.from(row.children).map((cell) => cell.textContent),
    ]);

  it("shows memory, CPU and disk one per row and opens the details", async () => {
    fetchHostStatus.mockResolvedValue(reading);
    await show(<HostStatusLine enabled />);
    expect(rows()).toEqual([
      ["memory", "hostStatusRowMemory", "6.4 GiB"],
      ["cpu", "hostStatusRowCpu", "23%"],
      ["disk", "hostStatusRowDisk", "47.0 GiB"],
    ]);
    await act(async () => {
      container.querySelector<HTMLButtonElement>("[data-host-status]")?.click();
      await pause();
    });
    const details = document.querySelector("[data-host-status-details]")?.textContent ?? "";
    expect(details).toContain("hostStatusLoad");
    expect(details).toContain("1.30");
    expect(details).toContain("hostStatusDiskTotal");
    expect(details).toContain("1,007 GiB");
    expect(document.querySelector("[data-host-status-disk-scope]")).not.toBeNull();
    expect(document.querySelector("[data-host-status-wsl]")).not.toBeNull();
  });

  it("leaves out a row the person turned off, and everything when none is left", async () => {
    fetchHostStatus.mockResolvedValue(reading);
    setStatusBarItem("cpu", false);
    await show(<HostStatusLine enabled />);
    expect(rows().map(([item]) => item)).toEqual(["memory", "disk"]);
    await act(async () => {
      setStatusBarItem("memory", false);
      setStatusBarItem("disk", false);
      await pause();
    });
    expect(container.querySelector("[data-host-status]")).toBeNull();
  });

  it("dims the readings as soon as a read fails and says they are not updated", async () => {
    fetchHostStatus.mockResolvedValue({
      ok: false,
      error: { code: "internal", message: "failed", httpStatus: 500 },
    });
    await show(<HostStatusLine enabled />);
    const button = container.querySelector<HTMLButtonElement>("[data-host-status]");
    expect(button?.dataset.stale).toBe("true");
    expect(rows().map(([, , value]) => value)).toEqual(["—", "—", "—"]);
    await act(async () => {
      button?.click();
      await pause();
    });
    expect(document.querySelector("[data-host-status-stale]")).not.toBeNull();
  });

  it("shows swap only with both figures and explains a shared limit and an estimate", async () => {
    fetchHostStatus.mockResolvedValue({
      ok: true,
      result: {
        ...reading.result,
        environment: "host",
        memory: { ...reading.result.memory, basis: "macos_free_inactive" },
        swap: { total_bytes: 8 * GIB, used_bytes: null },
        cgroup: {
          limit_bytes: 16 * GIB,
          usage_bytes: 15 * GIB,
          inactive_file_bytes: 0,
          headroom_estimate_bytes: GIB,
          scope: "ancestor",
        },
      },
    });
    await show(<HostStatusLine enabled />);
    await act(async () => {
      container.querySelector<HTMLButtonElement>("[data-host-status]")?.click();
      await pause();
    });
    const details = document.querySelector("[data-host-status-details]")?.textContent ?? "";
    expect(details).not.toContain("hostStatusSwap");
    expect(details).toContain("hostStatusLimit");
    expect(document.querySelector("[data-host-status-limit-shared]")).not.toBeNull();
    expect(document.querySelector("[data-host-status-estimate]")).not.toBeNull();
    expect(document.querySelector("[data-host-status-wsl]")).toBeNull();
    expect(document.querySelector("[data-host-status-stale]")).toBeNull();
  });

  it("renders nothing for a viewer without access or when the daemon refuses", async () => {
    fetchHostStatus.mockResolvedValue(reading);
    await show(<HostStatusLine enabled={false} />);
    expect(container.innerHTML).toBe("");
    expect(fetchHostStatus).not.toHaveBeenCalled();

    fetchHostStatus.mockResolvedValue({
      ok: false,
      error: { code: "permission_denied", message: "denied", httpStatus: 403 },
    });
    await show(<HostStatusLine enabled />);
    expect(container.innerHTML).toBe("");
  });
});
