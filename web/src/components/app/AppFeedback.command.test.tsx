// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import { useUIStore } from "../../stores/useUIStore";
import { AppFeedback } from "./AppFeedback";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${JSON.stringify(options)}` : key,
  }),
}));

// formatDaemonError's text for the daemon's `antigravity_login_required` error.
const ACP =
  "antigravity_login_required: Sign in to Antigravity on the CCCC host with `cccc setup --runtime antigravity --runtime-mode acp --login`, then start it again.";
const COMMAND = "cccc setup --runtime antigravity --runtime-mode acp --login";

describe("an error that names a command to run", () => {
  let host: HTMLDivElement;
  let root: Root;
  const writeText = vi.fn();
  const render = (errorMsg: string, dismissError = vi.fn()) =>
    act(async () =>
      root.render(
        <AppFeedback
          webReadOnly={false}
          errorMsg={errorMsg}
          notice={null}
          dismissError={dismissError}
          dismissNotice={vi.fn()}
        />,
      ),
    );
  const alert = () => host.querySelector<HTMLElement>('[role="alert"]')!;
  const copyKey = () =>
    [...alert().querySelectorAll("button")].find((button) =>
      button.textContent?.startsWith("commandError.cop"),
    )!;

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    writeText.mockReset().mockResolvedValue(undefined);
    // The browser boundary: the clipboard is where a copied command has to arrive.
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
    vi.useRealTimers();
    useUIStore.getState().dismissError();
    useUIStore.getState().dismissNotice();
  });

  it("says what to do, shows the command on its own, and copies exactly that command", async () => {
    await render(ACP);

    expect(alert().querySelector("[data-command-error]")?.getAttribute("data-command-error")).toBe(
      "antigravity_login_required",
    );
    expect(alert().textContent).toContain('commandError.runtimeLogin {"runtime":"Antigravity"}');
    expect(alert().querySelector("code")?.textContent).toBe(COMMAND);
    // Each word is its own inline block, so `--login` never wraps as `-` and `-login`.
    const words = [...alert().querySelectorAll("code > span.inline-block")];
    expect(words.map((word) => word.textContent)).toEqual(COMMAND.split(" "));

    await act(async () => copyKey().click());

    expect(writeText).toHaveBeenCalledExactlyOnceWith(COMMAND);
    expect(copyKey().textContent).toBe("commandError.copied");
  });

  it("keeps the daemon's own words available under the summary", async () => {
    await render(ACP);

    const details = alert().querySelector("details")!;
    expect(details.open).toBe(false);
    expect(details.querySelector("p")?.textContent).toBe(ACP);
  });

  it("says so when the command could not be copied", async () => {
    writeText.mockRejectedValue(new Error("fixture: clipboard denied"));
    // The fallback copy through a hidden field is refused as well.
    const execCommand = vi.fn(() => false);
    Object.defineProperty(document, "execCommand", { value: execCommand, configurable: true });
    await render(ACP);

    await act(async () => copyKey().click());

    expect(copyKey().textContent).toBe("commandError.copyFailed");
  });

  it("leaves an error without a command as the plain message it was", async () => {
    await render("daemon unavailable");

    expect(alert().querySelector("[data-command-error]")).toBeNull();
    expect(alert().querySelector("details")).toBeNull();
    expect(alert().textContent).toBe("daemon unavailable×");

    // A command quoted in some other error is part of its message, not a fix to copy.
    await render("Stop it with `cccc daemon stop --keep-agents` first.");
    expect(alert().querySelector("[data-command-error]")).toBeNull();
    expect(alert().textContent).toBe("Stop it with cccc daemon stop --keep-agents first.×");
  });

  it("stays on screen until dismissed, while a plain error still clears by itself", async () => {
    vi.useFakeTimers();

    useUIStore.getState().showError(ACP);
    vi.advanceTimersByTime(60_000);
    expect(useUIStore.getState().errorMsg).toBe(ACP);

    // A later plain error replaces it and goes away on the usual schedule.
    useUIStore.getState().showError("daemon unavailable");
    vi.advanceTimersByTime(7_999);
    expect(useUIStore.getState().errorMsg).toBe("daemon unavailable");
    vi.advanceTimersByTime(1);
    expect(useUIStore.getState().errorMsg).toBe("");

    // And a command error shown after a plain one is not cleared by the plain one's timer.
    useUIStore.getState().showError("daemon unavailable");
    useUIStore.getState().showError(ACP);
    vi.advanceTimersByTime(60_000);
    expect(useUIStore.getState().errorMsg).toBe(ACP);
  });

  it("keeps a longer error on screen for longer, up to a minute", () => {
    vi.useFakeTimers();
    const clearsAfter = (msg: string, ms: number) => {
      useUIStore.getState().showError(msg);
      vi.advanceTimersByTime(ms - 1);
      expect(useUIStore.getState().errorMsg).toBe(msg);
      vi.advanceTimersByTime(1);
      expect(useUIStore.getState().errorMsg).toBe("");
    };

    clearsAfter("x".repeat(80), 8_000);
    clearsAfter("x".repeat(290), 29_000);
    clearsAfter("x".repeat(5_000), 60_000);
  });

  it("keeps the confirmation that a notice action publishes", async () => {
    const { showNotice, dismissNotice } = useUIStore.getState();
    const confirmation = { message: "Undo complete" };
    const notice = {
      message: "Polished",
      actionLabel: "Undo",
      onAction: () => showNotice(confirmation),
    };
    showNotice(notice);
    await act(async () =>
      root.render(
        <AppFeedback
          webReadOnly={false}
          errorMsg=""
          notice={notice}
          dismissError={vi.fn()}
          dismissNotice={dismissNotice}
        />,
      ),
    );
    await act(async () => host.querySelector<HTMLButtonElement>('[role="status"] button')!.click());
    expect(useUIStore.getState().notice).toBe(confirmation);
  });
});
