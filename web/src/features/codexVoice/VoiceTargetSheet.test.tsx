// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { VoiceTargetView } from "../../services/api/codexVoice";
import { CHET_TARGET, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { VoiceTargetSheet } from "./VoiceTargetSheet";

const mocks = vi.hoisted(() => ({ fetchVoiceTargets: vi.fn() }));
vi.mock("../../services/api/codexVoice", () => ({ fetchVoiceTargets: mocks.fetchVoiceTargets }));
vi.mock("../../stores/useGroupStore", () => ({
  useGroupStore: (select: (state: { groupOrder: string[] }) => unknown) =>
    select({ groupOrder: [] }),
}));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { target?: string; name?: string }) => {
      const value = options?.target ?? options?.name;
      return value ? `${key}|${value}` : key;
    },
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const review: VoiceTargetView = {
  kind: "member",
  group_id: "g1",
  actor_id: "review",
  name: "审查",
  group_title: "样例组",
  runtime: "codex",
};
const roster = {
  groups: [
    {
      group_id: "g1",
      group_title: "样例组",
      members: [{ actor_id: "review", name: "审查", runtime: "codex" }],
    },
  ],
};

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  mocks.fetchVoiceTargets.mockReset().mockResolvedValue({ ok: true, result: roster });
  useVoiceTargetStore.setState({
    idle: CHET_TARGET,
    roster: null,
    rosterFailed: false,
    idleReset: null,
  });
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function controller(overrides: Partial<CodexVoiceSessionController> = {}) {
  return {
    target: CHET_TARGET,
    isEngaged: false,
    checking: false,
    isStarting: false,
    switchTarget: vi.fn(),
    canChooseTarget: true,
    ...overrides,
  } as unknown as CodexVoiceSessionController;
}

async function show(voice: CodexVoiceSessionController) {
  const onOpenChange = vi.fn();
  const onStart = vi.fn();
  await act(async () =>
    root.render(
      <VoiceTargetSheet
        open
        onOpenChange={onOpenChange}
        controller={voice}
        isDark={false}
        onStart={onStart}
      />,
    ),
  );
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  return { onOpenChange, onStart };
}

const startButton = () => document.querySelector<HTMLButtonElement>("[data-voice-target-start]");
const item = (text: string) =>
  [...document.querySelectorAll<HTMLElement>('[cmdk-item=""]')].find((node) =>
    node.textContent?.startsWith(text),
  )!;

it("before a call, sets who the call starts with and starts it from the button", async () => {
  const voice = controller();
  const { onOpenChange, onStart } = await show(voice);
  expect(startButton()?.textContent).toContain("voiceTarget.start|Chet");
  await act(async () => item("审查").click());
  expect(voice.switchTarget).toHaveBeenCalledWith(expect.objectContaining({ actor_id: "review" }));
  // Choosing keeps the sheet open so the start button can be pressed next.
  expect(onOpenChange).not.toHaveBeenCalled();
  await act(async () => startButton()!.click());
  expect(onOpenChange).toHaveBeenCalledWith(false);
  expect(onStart).toHaveBeenCalledTimes(1);
});

it("says when a remembered member left the roster, as the sidebar does", async () => {
  useVoiceTargetStore.setState({ idleReset: review });
  await show(controller());
  expect(document.querySelector("[data-voice-call-note]")?.textContent).toBe(
    "voiceTarget.reset|chat:voiceTarget.member|审查",
  );
});

it("during a call, switches and closes, with no start button", async () => {
  const voice = controller({ isEngaged: true, target: review });
  const { onOpenChange } = await show(voice);
  expect(startButton()).toBeNull();
  // The agent already talked to is no switch at all.
  await act(async () => item("审查").click());
  expect(voice.switchTarget).not.toHaveBeenCalled();
  expect(onOpenChange).toHaveBeenLastCalledWith(false);
  await act(async () => item("Chet").click());
  expect(voice.switchTarget).toHaveBeenCalledExactlyOnceWith(CHET_TARGET);
});
