// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { useComposerStore } from "../../stores/useComposerStore";
import { usePendingPageWork } from "../../stores/usePendingPageWork";
import { WebUpdateNotice } from "./WebUpdateNotice";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

afterEach(() => {
  useComposerStore.setState(useComposerStore.getInitialState(), true);
  usePendingPageWork.setState({ owners: new Set(), hasUnsentReply: undefined });
});

it("asks again only when the reload would lose something, and lets the user defer", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const confirm = vi.fn().mockReturnValue(false);
  vi.stubGlobal("confirm", confirm);
  const reload = vi.spyOn(window.location, "reload").mockImplementation(() => {});
  const dismiss = vi.fn();
  const host = document.createElement("div");
  const previous = document.createElement("button");
  Object.defineProperty(previous, "getClientRects", { value: () => [new DOMRect(0, 0, 10, 10)] });
  document.body.append(previous, host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<WebUpdateNotice onDismiss={dismiss} />));
    const buttons = host.querySelectorAll("button");
    expect(host.querySelector('[role="status"]')?.textContent).toBe("webUpdateAvailable");
    expect(reload).not.toHaveBeenCalled();
    // An answer started on a waiting card, then an unsent draft: declining keeps either.
    usePendingPageWork.setState({ hasUnsentReply: () => true });
    await act(async () => buttons[0].click());
    usePendingPageWork.setState({ hasUnsentReply: () => false });
    useComposerStore.setState({ composerText: "unsent" });
    await act(async () => buttons[0].click());
    expect(confirm.mock.calls).toEqual([["webUpdateReloadConfirm"], ["webUpdateReloadConfirm"]]);
    expect(reload).not.toHaveBeenCalled();
    confirm.mockReturnValue(true);
    await act(async () => buttons[0].click());
    expect(reload).toHaveBeenCalledOnce();
    // With nothing to lose, the click is the decision.
    useComposerStore.setState({ composerText: "" });
    confirm.mockClear();
    await act(async () => buttons[0].click());
    expect(confirm).not.toHaveBeenCalled();
    expect(reload).toHaveBeenCalledTimes(2);
    previous.focus();
    buttons[1].focus();
    await act(async () => {
      buttons[1].click();
      root.render(null);
    });
    expect(dismiss).toHaveBeenCalledOnce();
    expect(document.activeElement).toBe(previous);
  } finally {
    await act(async () => root.unmount());
    previous.remove();
    host.remove();
    vi.unstubAllGlobals();
    reload.mockRestore();
  }
});
