// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vite-plus/test";
import { VoiceMenuKey } from "./VoiceMenuKey";
import { VoiceStatusBar } from "./VoiceStatusBar";
import { liveVoiceController, voiceController } from "./voiceControllerTestSupport";

vi.mock("react-i18next", () => ({
  useTranslation: (ns: string | string[]) => ({
    t: (key: string) => (key.includes(":") ? key : `${Array.isArray(ns) ? ns[0] : ns}:${key}`),
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

describe("phone voice entries", () => {
  it("names who the call is with and the Group, with End call as the bar's only key", async () => {
    const controller = liveVoiceController();
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () => root.render(<VoiceStatusBar controller={controller} />));
    const bar = host.querySelector<HTMLElement>("[data-voice-status-bar]")!;
    expect(bar.textContent).toContain("Review");
    expect(bar.textContent).toContain("· Night shift");
    const keys = bar.querySelectorAll("button");
    expect(keys).toHaveLength(1);
    expect(keys[0].getAttribute("aria-label")).toBe("chat:voiceCall.endCall");
    await act(async () => keys[0].click());
    expect(controller.disconnect).toHaveBeenCalledOnce();
    await act(async () => root.unmount());
    host.remove();
  });

  it("opens the call panel from the menu key in any state, green during a call", () => {
    const idle = renderToStaticMarkup(
      <VoiceMenuKey controller={voiceController()} onOpenPanel={vi.fn()} />,
    );
    expect(idle).toContain('aria-label="chat:voiceCall.entry"');
    expect(idle).not.toMatch(/ disabled=""/);
    const inCall = renderToStaticMarkup(
      <VoiceMenuKey
        controller={liveVoiceController({ canChooseTarget: false })}
        onOpenPanel={vi.fn()}
      />,
    );
    expect(inCall).toContain("data-engaged");
    expect(inCall).toContain("text-emerald-700");
    expect(inCall).not.toMatch(/ disabled=""/);
    const failed = renderToStaticMarkup(
      <VoiceMenuKey
        controller={voiceController({ phase: "failed", error: "x" })}
        onOpenPanel={vi.fn()}
      />,
    );
    expect(failed).toContain('aria-label="chat:voiceCall.failedLabel"');
  });
});
