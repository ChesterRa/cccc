// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vite-plus/test";

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

const reloadPageOnRequest = vi.hoisted(() => vi.fn());

vi.mock("../../../src/features/connect/reloadPage", () => ({ reloadPageOnRequest }));
// Vitest puts its own words around what the factory below throws.
vi.mock("../../../src/utils/vitePreloadRecovery", () => ({ isDynamicImportError: () => true }));

vi.mock("../../../src/pages/chat/VoiceSecretaryComposerControl", () => {
  throw new TypeError("Failed to fetch dynamically imported module: /ui/voice-secretary.js");
});

describe("LazyVoiceSecretaryComposerControl load failure", () => {
  it("offers a refresh in its place without throwing into the React tree", async () => {
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { LazyVoiceSecretaryComposerControl } =
      await import("../../../src/pages/chat/LazyVoiceSecretaryComposerControl");
    const host = document.createElement("div");
    const root = createRoot(host);

    await act(async () =>
      root.render(
        <LazyVoiceSecretaryComposerControl
          isDark={false}
          selectedGroupId="g-1"
          busy=""
          variant="assistantRow"
        />,
      ),
    );

    const button = () => host.querySelector<HTMLButtonElement>("button:not([disabled])");
    await vi.waitFor(() =>
      expect(button()?.getAttribute("aria-label")).toMatch(/failed|加载失败|読み込めません/i),
    );
    expect(consoleError).not.toHaveBeenCalled();
    await act(async () => button()!.click());
    expect(reloadPageOnRequest).toHaveBeenCalledTimes(1);

    await act(async () => root.unmount());
    consoleError.mockRestore();
  });
});
