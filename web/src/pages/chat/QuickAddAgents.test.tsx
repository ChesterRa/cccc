// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { Actor, RuntimeInfo } from "../../types";

const mocks = vi.hoisted(() => ({
  t: (key: string, values?: { label?: string; count?: number }) =>
    values ? `${key}:${values.label ?? values.count}` : key,
  addActor: vi.fn(),
  startActor: vi.fn(),
  startGroup: vi.fn(),
}));
vi.mock("react-i18next", async (original) => ({
  ...(await original<typeof import("react-i18next")>()),
  useTranslation: () => ({ t: mocks.t }),
}));
vi.mock("../../services/api", () => ({ addActor: mocks.addActor, startActor: mocks.startActor }));
vi.mock("../../hooks/useGroupActions", () => ({
  useGroupActions: () => ({ handleGroupControl: mocks.startGroup }),
}));
import { useGroupStore, useUIStore } from "../../stores";
import { QuickAddAgents } from "./QuickAddAgents";

const actor = (id: string) => ({ id, role: "foreman", enabled: true }) as Actor;
const runtimes = (...available: string[]): RuntimeInfo[] =>
  ["codex", "claude", "pi", "web_model", "custom", "qoder", "kimi", "omp", "grok", "amp"].map(
    (name) => ({
      name,
      display_name: name,
      available: available.includes(name),
      mode_availability: {
        default: available.includes(name),
        acp: available.includes(name) || available.includes(`${name}:acp`),
      },
    }),
  );
const more = vi.fn();
const { startGroup } = mocks;
/** Members the Group's list gains when it is read again. */
let joining: Actor[];
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.clearAllMocks();
  joining = [];
  mocks.addActor.mockResolvedValue({ ok: true, result: {} });
  mocks.startActor.mockResolvedValue({ ok: true, result: {} });
  useUIStore.setState({ errorMsg: "" });
  useGroupStore.setState({
    selectedGroupId: "g",
    actors: [],
    runtimes: runtimes("claude", "codex"),
    runtimeDetectionStatus: "ready",
    refreshRuntimes: vi.fn(async () => {}),
    refreshActors: vi.fn(async () => {
      useGroupStore.setState((state) => ({ actors: [...state.actors, ...joining.splice(0)] }));
    }),
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function render() {
  await act(async () =>
    root.render(
      <QuickAddAgents groupId="g" isDark={false} hint="hint" onMore={more}>
        <i>the form's button</i>
      </QuickAddAgents>,
    ),
  );
}
const keys = () => [...host.querySelectorAll("button")].map((key) => key.textContent);
async function press(text: string) {
  const key = [...host.querySelectorAll("button")].find((item) => item.textContent === text);
  await act(async () => key!.click());
}

it("offers each agent CLI found here, in the usual order, and never a Web Model", async () => {
  useGroupStore.setState({ runtimes: runtimes("codex", "claude", "pi", "web_model", "custom") });
  await render();
  expect(keys()).toEqual(["Claude Code", "Codex CLI", "Pi", "quickAddMore"]);
  expect(host.textContent).toContain("hint");
  expect(host.querySelector("button")!.getAttribute("aria-label")).toBe("quickAddOne:Claude Code");
  await press("quickAddMore");
  expect(more).toHaveBeenCalledOnce();
  expect(mocks.addActor).not.toHaveBeenCalled();
});

it.each([
  ["nothing is found", { runtimes: runtimes() }],
  ["looking failed", { runtimeDetectionStatus: "error" as const }],
])("leaves the usual button in place when %s", async (_, state) => {
  useGroupStore.setState(state);
  await render();
  expect(host.innerHTML).toBe("<i>the form's button</i>");
});

it("shows neither keys nor the button while it is still looking", async () => {
  useGroupStore.setState({ runtimeDetectionStatus: "loading" });
  await render();
  expect(host.innerHTML).toBe("");
});

it("lists six and opens the rest in place", async () => {
  useGroupStore.setState({
    runtimes: runtimes("claude", "codex", "pi", "kimi", "omp", "grok", "amp"),
  });
  await render();
  expect(keys().slice(-2)).toEqual(["quickAddRest:1", "quickAddMore"]);
  await press("quickAddRest:1");
  expect(keys()).toHaveLength(8);
});

it("adds the first as foreman and starts the Group", async () => {
  await render();
  joining = [actor("codex-1")];
  await press("Codex CLI");
  expect(mocks.addActor.mock.calls[0].slice(0, 5)).toEqual([
    "g",
    "codex-1",
    "foreman",
    "codex",
    "",
  ]);
  expect(startGroup).toHaveBeenCalledExactlyOnceWith("g", "launch");
  expect(mocks.startActor).not.toHaveBeenCalled();
});

it("starts only the new one when somebody is already in, the same CLI included", async () => {
  useGroupStore.setState({ actors: [actor("claude-1")] });
  await render();
  joining = [actor("claude-2")];
  await press("Claude Code");
  expect(mocks.addActor.mock.calls[0].slice(1, 4)).toEqual(["claude-2", "peer", "claude"]);
  expect(mocks.startActor).toHaveBeenCalledWith("g", "claude-2");
  expect(startGroup).not.toHaveBeenCalled();
});

it("adds Qoder in the mode the form starts with", async () => {
  useGroupStore.setState({ runtimes: runtimes("qoder:acp") });
  await render();
  joining = [actor("qoder-1")];
  await act(async () => host.querySelector("button")!.click());
  expect(mocks.addActor.mock.calls[0][6]).toEqual({ runtimeMode: "acp" });
});

it("adds one for two quick presses", async () => {
  let answer = (_: unknown) => {};
  mocks.addActor.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  await render();
  const key = host.querySelector("button")!;
  await act(async () => {
    key.click();
    key.click();
  });
  await act(async () => answer({ ok: true, result: {} }));
  expect(mocks.addActor).toHaveBeenCalledOnce();
});

it("starts the Group it was pressed in after the user opens another", async () => {
  let answer = (_: unknown) => {};
  mocks.addActor.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  await render();
  await press("Claude Code");
  useGroupStore.setState({ selectedGroupId: "other", actors: [actor("claude-1")] });
  await act(async () => answer({ ok: true, result: {} }));
  expect(startGroup).toHaveBeenCalledExactlyOnceWith("g", "launch");
});

it.each([
  ["refused", "x"],
  ["lost", "NETWORK_ERROR"],
])(
  "starts nobody when the reply was %s, even if that name is now in the Group",
  async (_, code) => {
    mocks.addActor.mockResolvedValue({ ok: false, error: { code, message: "no reply" } });
    await render();
    joining = [actor("claude-1")];
    await press("Claude Code");
    expect(useGroupStore.getState().actors).toHaveLength(1);
    expect(startGroup).not.toHaveBeenCalled();
    expect(mocks.startActor).not.toHaveBeenCalled();
    expect(useUIStore.getState().errorMsg).toContain("no reply");
  },
);

it("starts nobody and says why when the agent was not added", async () => {
  mocks.addActor.mockResolvedValue({ ok: false, error: { code: "x", message: "refused" } });
  await render();
  await press("Claude Code");
  expect(startGroup).not.toHaveBeenCalled();
  expect(useUIStore.getState().errorMsg).toContain("refused");
  expect(host.querySelector<HTMLButtonElement>("button")!.disabled).toBe(false);
});
