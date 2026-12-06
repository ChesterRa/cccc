// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

const { fetchHostStatus } = vi.hoisted(() => ({ fetchHostStatus: vi.fn() }));
vi.mock("../../services/api/hostStatus", () => ({ fetchHostStatus }));

import {
  HOST_STATUS_INTERVAL_MS,
  resetHostStatusForTests,
  useHostStatus,
  type HostStatusSnapshot,
} from "./useHostStatus";

const ok = (available: number) => ({
  ok: true,
  result: { memory: { total_bytes: 8_000, available_bytes: available }, cpu: { busy_percent: 10 } },
});
const refused = (httpStatus: number, code = "error") => ({
  ok: false,
  error: { code, message: code, httpStatus },
});

let visibility: DocumentVisibilityState = "visible";
function setVisibility(next: DocumentVisibilityState) {
  visibility = next;
  document.dispatchEvent(new Event("visibilitychange"));
}

describe("shared host reading", () => {
  let container: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  const seen: HostStatusSnapshot[] = [];

  function Probe({ enabled }: { enabled: boolean }) {
    seen.push(useHostStatus(enabled));
    return null;
  }

  async function render(node: React.ReactNode) {
    await act(async () => {
      root.render(node);
    });
  }

  async function advance(ms: number) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
    });
  }

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.useFakeTimers();
    visibility = "visible";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => visibility,
    });
    fetchHostStatus.mockReset();
    seen.length = 0;
    container = document.createElement("div");
    document.body.append(container);
    root = createRoot(container);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    container.remove();
    resetHostStatusForTests();
    vi.useRealTimers();
  });

  it("reads at once, then every interval, and shares one read between callers", async () => {
    fetchHostStatus.mockResolvedValue(ok(4_000));
    await render(
      <>
        <Probe enabled />
        <Probe enabled />
      </>,
    );
    await advance(0);
    expect(fetchHostStatus).toHaveBeenCalledTimes(1);
    expect(seen.at(-1)?.reading?.memoryAvailable).toBe(4_000);
    await advance(HOST_STATUS_INTERVAL_MS);
    expect(fetchHostStatus).toHaveBeenCalledTimes(2);
  });

  it("asks nothing while the page is hidden and reads once when it shows again", async () => {
    fetchHostStatus.mockResolvedValue(ok(4_000));
    await render(<Probe enabled />);
    await advance(0);
    act(() => setVisibility("hidden"));
    await advance(HOST_STATUS_INTERVAL_MS * 3);
    expect(fetchHostStatus).toHaveBeenCalledTimes(1);
    act(() => setVisibility("visible"));
    await advance(0);
    expect(fetchHostStatus).toHaveBeenCalledTimes(2);
  });

  it("does not read for a disabled caller, nor after the last caller leaves", async () => {
    fetchHostStatus.mockResolvedValue(ok(4_000));
    await render(<Probe enabled={false} />);
    await advance(HOST_STATUS_INTERVAL_MS * 2);
    expect(fetchHostStatus).not.toHaveBeenCalled();
    await render(<Probe enabled />);
    await advance(0);
    await render(<Probe enabled={false} />);
    await advance(HOST_STATUS_INTERVAL_MS * 2);
    expect(fetchHostStatus).toHaveBeenCalledTimes(1);
  });

  it("stops asking once the daemon refuses or lacks the reading", async () => {
    fetchHostStatus.mockResolvedValue(refused(403));
    await render(<Probe enabled />);
    await advance(HOST_STATUS_INTERVAL_MS * 3);
    expect(fetchHostStatus).toHaveBeenCalledTimes(1);
    expect(seen.at(-1)?.unavailable).toBe("denied");

    resetHostStatusForTests();
    await act(async () => root.unmount());
    root = createRoot(container);
    fetchHostStatus.mockReset();
    fetchHostStatus.mockResolvedValue(refused(400, "unknown_op"));
    await render(<Probe enabled />);
    await advance(HOST_STATUS_INTERVAL_MS * 2);
    expect(fetchHostStatus).toHaveBeenCalledTimes(1);
    expect(seen.at(-1)?.unavailable).toBe("unsupported");
  });

  it("keeps the last good reading through a failed read and marks it failed", async () => {
    fetchHostStatus.mockResolvedValueOnce(ok(4_000)).mockResolvedValueOnce(refused(500));
    await render(<Probe enabled />);
    await advance(0);
    await advance(HOST_STATUS_INTERVAL_MS);
    const last = seen.at(-1);
    expect(last?.failed).toBe(true);
    expect(last?.reading?.memoryAvailable).toBe(4_000);
    expect(last?.unavailable).toBeNull();
  });
});
