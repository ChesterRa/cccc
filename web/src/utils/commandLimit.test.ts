import { beforeAll, describe, expect, it } from "vitest";
import { runtimeSwitchErrorMessage } from "../features/runtimeSwitch/runtimeSwitchOutcome";
import i18n from "../i18n";
import { setsCodexLimits, skippedApprovalsNote } from "./commandLimit";
import { formatDaemonError } from "./daemonErrorText";

const refused = (details: Record<string, unknown>) =>
  formatDaemonError({ code: "command_limit_unsupported", message: "raw", details });

describe("a start command whose limit CCCC cannot keep", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh");
  });

  it("names the option, what CCCC uses, and what to write instead", () => {
    expect(refused({ reason: "codex_approval", option: "-a on-request" })).toBe(
      "CCCC 启动 Codex 时固定用 approval_policy=never，命令里的 -a on-request 没法保留。没有另写限制的话，删掉它就是全放开；想限制它，用 --sandbox read-only 或 --sandbox workspace-write。",
    );
    expect(refused({ reason: "claude_mode", option: "--permission-mode plan" })).toBe(
      "CCCC 启动 Claude Code 时固定用 --dangerously-skip-permissions，命令里的 --permission-mode plan 没法保留。没有另写限制的话，删掉它就是全放开；想限制它，用 --disallowedTools Bash,Edit,Write,NotebookEdit。",
    );
    expect(refused({ reason: "codex_sandbox", option: "" })).toBe(
      "命令里只能写一种沙箱：read-only、workspace-write 或 danger-full-access。",
    );
    expect(refused({ reason: "codex_unconfirmed", option: "read-only" })).toBe(
      "命令里要了 read-only 沙箱，Codex 没有确认，所以这次没有启动。",
    );
  });

  it("names the member of a Group start, and says when the old one still runs", () => {
    expect(refused({ reason: "codex_sandbox", option: "", actor_id: "reviewer" })).toMatch(
      /^reviewer: 命令里只能写一种沙箱/,
    );
    expect(refused({ reason: "codex_sandbox", option: "", still_running: true })).toMatch(
      /danger-full-access。原来那位还开着，照旧按老权限跑。$/,
    );
  });

  it("gives a refused switch the same words", () => {
    const error = {
      code: "command_limit_unsupported",
      message: "raw",
      details: { reason: "codex_sandbox", option: "" },
    };
    const t = i18n.getFixedT("zh", "actors");
    expect(runtimeSwitchErrorMessage(error, t)).toMatch(
      /命令里只能写一种沙箱：read-only、workspace-write 或 danger-full-access。$/,
    );
  });

  it("keeps the daemon's own text for a reason this build does not know", () => {
    expect(refused({ reason: "another", option: "x" })).toBe("command_limit_unsupported: raw");
  });

  it.each([
    ["codex", "codex -m gpt-5", true],
    ["codex", "codex -a on-request", true],
    ["codex", "codex --yolo", false],
    ["codex", "codex --dangerously-bypass-approvals-and-sandbox --search", false],
    ["codex", "codex -s read-only", false],
    ["codex", 'codex -c sandbox_mode="read-only"', false],
    ["codex", "codex -c 'sandbox_mode = \"read-only\"'", false],
    ["codex", "codex --config=sandbox_mode=read-only", false],
    ["codex", "codex -m sandbox-1 --profile sandbox", true],
    ["claude", "claude --model opus", true],
    ["claude", "claude --dangerously-skip-permissions", false],
    ["codex", "", false],
    ["pi", "pi", false],
  ])("says for %s that `%s` still skips approvals: %s", (runtime, command, said) => {
    const note = skippedApprovalsNote(i18n.t, runtime, command);
    expect(Boolean(note)).toBe(said);
    if (said)
      expect(note).toMatch(/^CCCC 会加回跳过确认的参数，它一般不会停下来问你。想限制它，用 /);
  });

  it("finds a Codex command that sets its own limits", () => {
    for (const command of [
      "codex -s read-only",
      "codex -a never",
      ["codex", "--sandbox=x"],
      "codex -c default_permissions=review",
      "codex -c approval_policy.granular.rules=true",
    ]) {
      expect(setsCodexLimits(command)).toBe(true);
    }
    for (const command of [
      "codex -m sandbox-1 --profile approval",
      "codex --dangerously-bypass-approvals-and-sandbox",
    ]) {
      expect(setsCodexLimits(command)).toBe(false);
    }
  });
});
