// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import { useGroupStore } from "../../stores";
import type { RuntimeInfo } from "../../types";
import { RuntimeSelector } from "./RuntimeSelector";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
  Trans: ({ i18nKey }: { i18nKey: string }) => i18nKey,
}));

describe("RuntimeSelector status line", () => {
  const host = document.createElement("div");
  let root: Root;
  const previous = useGroupStore.getState();
  const render = async (quietWhenDetected: boolean) => {
    await act(async () =>
      root.render(
        <RuntimeSelector
          value="codex"
          onChange={() => undefined}
          showHint={false}
          quietWhenDetected={quietWhenDetected}
        />,
      ),
    );
  };
  const show = async (available: boolean, quietWhenDetected: boolean) => {
    useGroupStore.setState({
      runtimes: [{ name: "codex", available } as RuntimeInfo],
      runtimeDetectionStatus: "ready",
    });
    await render(quietWhenDetected);
  };
  const status = () => host.querySelector('[role="status"]')?.textContent;
  const recheck = () =>
    [...host.querySelectorAll("button")].find((node) =>
      node.textContent?.includes("runtimeDetection.recheck"),
    );

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    useGroupStore.setState(previous, true);
  });

  it("allows rechecking detection after reopening with an already detected selected CLI", async () => {
    const codex = { name: "codex", available: true } as RuntimeInfo;
    const claude = { name: "claude", available: false } as RuntimeInfo;
    const refresh = vi.fn(async () => {
      useGroupStore.setState({ runtimes: [codex, { ...claude, available: true }] });
    });
    useGroupStore.setState({
      runtimes: [codex, claude],
      runtimeDetectionStatus: "ready",
      refreshRuntimes: refresh,
    });

    await render(true);
    expect(status()).toBeUndefined();
    expect(recheck()?.disabled).toBe(false);

    await act(async () => root.render(null));
    await render(true);
    await act(async () => recheck()!.click());

    expect(refresh).toHaveBeenCalledOnce();
    expect(useGroupStore.getState().runtimes[1].available).toBe(true);
  });

  it("still warns about a missing runtime and offers to check again", async () => {
    await show(false, true);

    expect(status()).toBe("runtimeDetection.missing");
    expect(recheck()).toBeDefined();
  });

  it.each(["qoder", "vibe"] as const)(
    "marks %s as a preview and checks availability for the selected mode",
    async (runtime) => {
      useGroupStore.setState({
        runtimes: [
          {
            name: runtime,
            display_name: runtime,
            available: true,
            mode_availability: { default: false, acp: true },
          },
        ],
        runtimeDetectionStatus: "ready",
      });
      await act(async () =>
        root.render(<RuntimeSelector value={runtime} onChange={vi.fn()} showHint={false} />),
      );
      expect(host.textContent).toContain(`${runtime}PreviewLabel`);
      expect(host.textContent).toContain(`${runtime}PreviewHint`);
      expect(status()).toBe("TUI: runtimeDetection.missing");
      await act(async () =>
        root.render(
          <RuntimeSelector value={runtime} runtimeMode="acp" onChange={vi.fn()} showHint={false} />,
        ),
      );
      expect(status()).toBe("ACP: runtimeDetection.detected");
    },
  );

  it("offers no recheck for a Web Model runtime, which has no local CLI to find", async () => {
    useGroupStore.setState({ runtimes: [], runtimeDetectionStatus: "ready" });
    await act(async () =>
      root.render(
        <RuntimeSelector
          value="grok_web_model"
          onChange={() => undefined}
          showHint={false}
          quietWhenDetected
        />,
      ),
    );

    expect(status()).toBeUndefined();
    expect(recheck()).toBeUndefined();
  });

  it("reports a found runtime by default", async () => {
    await show(true, false);

    expect(status()).toBe("runtimeDetection.detected");
    expect(recheck()).toBeDefined();
  });
});
