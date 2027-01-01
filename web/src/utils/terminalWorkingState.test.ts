import { describe, expect, it } from "vite-plus/test";

import {
  getActorDisplayWorkingState,
  stripInactiveTerminalWorkingBanners,
} from "./terminalWorkingState";

describe("terminal working state", () => {
  const unreported = {
    running: true,
    effective_working_state: "waiting",
    effective_working_reason: "pty_running_state_unknown",
  };
  const report = (state: "idle" | "working" | "blocked" | "error" | "done") => ({
    session_started_at: "2026-09-26T10:00:00.000001Z",
    revision: 1,
    state,
    waiting_for: null,
  });

  it("shows a running terminal that reports nothing as unknown, neither idle nor waiting", () => {
    // Its output can be a clock or a replayed screen, so nothing says a turn is under way.
    expect(getActorDisplayWorkingState(unreported)).toBe("unknown");
  });

  it("follows the terminal's own report", () => {
    expect(
      getActorDisplayWorkingState({ ...unreported, terminal_program_status: report("working") }),
    ).toBe("working");
    expect(
      getActorDisplayWorkingState({ ...unreported, terminal_program_status: report("idle") }),
    ).toBe("idle");
    expect(
      getActorDisplayWorkingState({ ...unreported, terminal_program_status: report("done") }),
    ).toBe("idle");
    expect(
      getActorDisplayWorkingState({ ...unreported, terminal_program_status: report("blocked") }),
    ).toBe("waiting");
    expect(
      getActorDisplayWorkingState({ ...unreported, terminal_program_status: report("error") }),
    ).toBe("error");
    expect(
      getActorDisplayWorkingState({
        ...unreported,
        running: false,
        effective_working_state: "stopped",
        terminal_program_status: report("working"),
      }),
    ).toBe("stopped");
  });

  it("keeps the daemon's state for every other source", () => {
    expect(
      getActorDisplayWorkingState({
        running: true,
        effective_working_state: "unknown",
        effective_working_reason: "runtime_owner_unavailable",
      }),
    ).toBe("unobservable");
    expect(
      getActorDisplayWorkingState({
        running: true,
        effective_working_state: "unknown",
        effective_working_reason: "headless_running_state_unknown",
      }),
    ).toBe("unknown");
    expect(
      getActorDisplayWorkingState({
        running: true,
        effective_working_state: "working",
        effective_working_reason: "antigravity_hook",
      }),
    ).toBe("working");
    expect(getActorDisplayWorkingState({ running: true, effective_working_state: "waiting" })).toBe(
      "waiting",
    );
    expect(getActorDisplayWorkingState({ running: false })).toBe("idle");
  });

  it("hides working banners from display when the actor is not working", () => {
    expect(
      stripInactiveTerminalWorkingBanners("\n◦ Working  9m 41s • esc to interrupt)", "idle"),
    ).toBe("");
  });

  it("hides corrupted working banners from display when the actor is not working", () => {
    expect(stripInactiveTerminalWorkingBanners("•�Working      40  03", "idle")).toBe("");
  });

  it("does not trim non-banner output while filtering", () => {
    expect(stripInactiveTerminalWorkingBanners("\nhello\n", "idle")).toBe("\nhello\n");
  });

  it("hides working banners from display while the actor is working", () => {
    expect(
      stripInactiveTerminalWorkingBanners("\n◦ Working  9m 41s • esc to interrupt)", "working"),
    ).toBe("");
  });
});
