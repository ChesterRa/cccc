// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useActorActions } from "./useActorActions";
import { useGroupStore, useUIStore } from "../stores";
import * as api from "../services/api";
import type { Actor } from "../types";

type StartReply = Awaited<ReturnType<typeof api.startActor>>;

const SIGNED_OUT = {
  ok: false,
  error: {
    code: "antigravity_login_required",
    message:
      "Sign in to Antigravity on the CCCC host with `cccc setup --runtime antigravity --runtime-mode acp --login`, then start it again.",
  },
} as StartReply;
const STARTED = { ok: true, result: {} } as StartReply;

const a = { id: "a", running: false } as Actor;
const b = { id: "b", running: false } as Actor;

let actions!: ReturnType<typeof useActorActions>;
function Probe() {
  actions = useActorActions("g1");
  return null;
}

const originalGroup = useGroupStore.getState();
const originalUI = useUIStore.getState();
let root: ReturnType<typeof createRoot>;
let host: HTMLDivElement;

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useGroupStore.setState({
    refreshActors: vi.fn().mockResolvedValue(undefined),
    refreshGroups: vi.fn().mockResolvedValue(undefined),
    clearStreamingEventsForActor: vi.fn(),
  });
  useUIStore.setState({ actorBusy: {} });
  useUIStore.getState().dismissError();
  host = document.createElement("div");
  root = createRoot(host);
  await act(async () => root.render(<Probe />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
  useUIStore.getState().dismissError();
  useGroupStore.setState(originalGroup);
  useUIStore.setState(originalUI);
});

it.each([
  {
    entry: "Start",
    mock: () => vi.spyOn(api, "startActor"),
    run: () => actions.toggleActorEnabled(a, false),
  },
  {
    entry: "Restart",
    mock: () => vi.spyOn(api, "restartActor"),
    run: () => actions.relaunchActor(a),
  },
])("closes a member's sign-in error once $entry succeeds for it", async ({ mock, run }) => {
  mock().mockResolvedValueOnce(SIGNED_OUT).mockResolvedValueOnce(STARTED);

  await act(async () => run());
  expect(useUIStore.getState().errorMsg).toMatch(/^antigravity_login_required: /);
  expect(useUIStore.getState().errorOrigin).toEqual({ groupId: "g1", actorId: "a" });

  await act(async () => run());
  expect(useUIStore.getState().errorMsg).toBe("");
  expect(useUIStore.getState().errorOrigin).toBeNull();
});

it("ties only a sign-in refusal of Start to the member, and a Stop does not close it", async () => {
  const failed = {
    ok: false,
    error: { code: "runtime_start_failed", message: "boom" },
  } as StartReply;
  vi.spyOn(api, "startActor").mockResolvedValueOnce(failed).mockResolvedValueOnce(SIGNED_OUT);
  const stop = vi.spyOn(api, "stopActor").mockResolvedValue(STARTED);

  await act(async () => actions.toggleActorEnabled(a, false));
  expect(useUIStore.getState().errorMsg).not.toBe("");
  expect(useUIStore.getState().errorOrigin).toBeNull();

  await act(async () => actions.toggleActorEnabled(a, false));
  const shown = useUIStore.getState().errorMsg;
  expect(useUIStore.getState().errorOrigin).toEqual({ groupId: "g1", actorId: "a" });

  await act(async () => actions.toggleActorEnabled(a, true));
  expect(stop).toHaveBeenCalledOnce();
  expect(useUIStore.getState().errorMsg).toBe(shown);
});

it("keeps the error when another member starts, or when a newer error arrived meanwhile", async () => {
  let finishRetry!: (reply: StartReply) => void;
  vi.spyOn(api, "startActor").mockImplementation(async (_groupId, actorId) => {
    if (actorId === "b") return STARTED;
    if (!useUIStore.getState().errorMsg) return SIGNED_OUT;
    return new Promise<StartReply>((resolve) => {
      finishRetry = resolve;
    });
  });

  await act(async () => actions.toggleActorEnabled(a, false));
  const shown = useUIStore.getState().errorMsg;
  expect(shown).toMatch(/^antigravity_login_required: /);

  // Another member's success leaves a's error alone.
  await act(async () => actions.toggleActorEnabled(b, false));
  expect(useUIStore.getState().errorMsg).toBe(shown);

  // a's retry is in flight when the same words are shown again from elsewhere.
  let retry!: Promise<void>;
  await act(async () => {
    retry = actions.toggleActorEnabled(a, false);
  });
  await act(async () => useUIStore.getState().showError(shown, { groupId: "g1", actorId: "a" }));
  await act(async () => {
    finishRetry(STARTED);
    await retry;
  });
  expect(useUIStore.getState().errorMsg).toBe(shown);
  expect(useUIStore.getState().errorOrigin).toEqual({ groupId: "g1", actorId: "a" });
});

it.each([
  { entry: "Start", run: () => actions.toggleActorEnabled(a, false) },
  { entry: "Restart", run: () => actions.relaunchActor(a) },
  { entry: "New session", run: () => actions.startNewActorSession(a) },
])("$entry says that a CLI is too old until that member's next try", async ({ run }) => {
  let installed = "1.19.6";
  const answer = async (_groupId: string, actorId: string) =>
    actorId === "a" && installed === "1.19.6"
      ? ({
          ok: false,
          error: {
            code: "io_error",
            message: "runtime_error: OpenCode 1.19.6 is unsupported",
            details: { failed_actors: [{ actor_id: "a", reason: "command_outdated" }] },
          },
        } as StartReply)
      : STARTED;
  vi.spyOn(api, "startActor").mockImplementation(answer);
  vi.spyOn(api, "restartActor").mockImplementation(answer);
  vi.spyOn(api, "newActorSession").mockImplementation(answer);

  await act(async () => run());
  const said = useUIStore.getState().notice;
  expect(said?.message).toContain("too old");
  expect(useUIStore.getState().errorMsg).toBe("");

  // Another member's start answers nothing about this one.
  await act(async () => actions.toggleActorEnabled(b, false));
  expect(useUIStore.getState().notice).toBe(said);

  installed = "2.6.7";
  await act(async () => run());
  expect(useUIStore.getState().notice).toBeNull();
});
