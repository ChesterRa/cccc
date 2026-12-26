// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import type { Actor } from "../../types";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string, v: { label: string }) => `${key} ${v.label}` }),
}));
import { MemberTerminalNotices } from "./MemberTerminalNotices";

it("names each member that needs its terminal, a slow start only after the usual wait", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const open = vi.fn();
  const host = document.createElement("div");
  const root = createRoot(host);
  const actors = [
    { id: "ready", running: true },
    { id: "claude-1", runtime: "claude", running: true, runtime_confirmation_required: true },
    { id: "codex-1", running: true, runtime_startup_input: { generation: "one" } },
    { id: "stopped", running: false, runtime_startup_input: { generation: "two" } },
  ] as Actor[];
  await act(async () =>
    root.render(<MemberTerminalNotices groupId="g" actors={actors} onOpen={open} />),
  );
  const shown = () => [...host.querySelectorAll("button")].map((key) => key.textContent);
  expect(shown()).toEqual(["actors:runtimeConfirmationRequired claude-1"]);
  await act(async () => vi.advanceTimersByTime(8000));
  expect(shown()).toEqual([
    "actors:runtimeConfirmationRequired claude-1",
    "memberTerminalNotReady codex-1",
  ]);
  host.querySelectorAll("button")[1].click();
  expect(open).toHaveBeenCalledExactlyOnceWith("codex-1");
  await act(async () => root.unmount());
  vi.useRealTimers();
});
