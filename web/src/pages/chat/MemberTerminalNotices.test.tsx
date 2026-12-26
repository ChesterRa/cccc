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

it("names only waits reported by the terminal that is starting", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const host = document.createElement("div");
  const root = createRoot(host);
  const open = vi.fn();
  const report = {
    session_started_at: "pty-a",
    revision: 1,
    state: "blocked" as const,
    waiting_for: "permission" as const,
  };
  const actor = {
    id: "kimi",
    running: true,
    effective_working_reason: "pty_running_state_unknown",
    runtime_startup_input: { generation: "pty-a" },
    terminal_program_status: report,
  } as Actor;
  const render = async (patch: Partial<Actor>) => {
    await act(async () =>
      root.render(
        <MemberTerminalNotices groupId="g" actors={[{ ...actor, ...patch }]} onOpen={open} />,
      ),
    );
    return host.textContent;
  };
  try {
    expect(await render({})).toBe("memberTerminalPermission kimi");
    host.querySelector("button")!.click();
    expect(open).toHaveBeenCalledExactlyOnceWith("kimi");
    for (const [waiting_for, expected] of [
      ["auth", "memberTerminalAuth"],
      ["question", "memberTerminalQuestion"],
      [null, "memberTerminalInput"],
    ] as const) {
      expect(await render({ terminal_program_status: { ...report, waiting_for } })).toBe(
        expected + " kimi",
      );
    }
    expect(await render({ runtime_confirmation_required: true, runtime: "claude" })).toBe(
      "actors:runtimeConfirmationRequired kimi",
    );
    await act(async () => vi.advanceTimersByTime(8000));
    expect(
      await render({ terminal_program_status: { ...report, session_started_at: "old" } }),
    ).toBe("memberTerminalNotReady kimi");
    expect(await render({ runtime_startup_input: null })).toBe("");
    expect(await render({ running: false })).toBe("");
  } finally {
    await act(async () => root.unmount());
    vi.useRealTimers();
  }
});
