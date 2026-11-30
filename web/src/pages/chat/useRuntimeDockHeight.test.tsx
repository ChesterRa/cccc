// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { useRuntimeDockHeight } from "./useRuntimeDockHeight";

it("keeps room while the dock is hidden and measures the next Group afresh", async () => {
  const host = document.createElement("div");
  const dock = document.createElement("div");
  const root = createRoot(host);
  let height = 48.25;
  let notify = () => {};
  const observe = vi.fn();
  vi.spyOn(dock, "getBoundingClientRect").mockImplementation(() => new DOMRect(0, 0, 0, height));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        notify = callback;
      }
      observe = observe;
      disconnect() {}
    },
  );

  function Readout({ element, groupId }: { element: HTMLElement | null; groupId: string }) {
    return <output>{useRuntimeDockHeight(element, groupId)}</output>;
  }
  const render = (element: HTMLElement | null, groupId: string) =>
    act(async () => root.render(<Readout element={element} groupId={groupId} />));
  try {
    await render(dock, "first");
    expect(observe).toHaveBeenCalledWith(dock, { box: "border-box" });
    expect(host.textContent).toBe("49");
    height = 0;
    await act(async () => notify());
    expect(host.textContent).toBe("49");

    await render(dock, "second");
    expect(host.textContent).toBe("0");
    height = 70;
    await act(async () => notify());
    expect(host.textContent).toBe("70");
    await render(null, "second");
    expect(host.textContent).toBe("0");
  } finally {
    await act(async () => root.unmount());
    vi.unstubAllGlobals();
  }
});
