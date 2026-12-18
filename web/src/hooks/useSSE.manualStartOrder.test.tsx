// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import * as api from "../services/api";
import { useGroupStore } from "../stores";
import { refreshActorsInFlight } from "../stores/groupStoreCore";
import type { Actor } from "../types";

const network = vi.hoisted(() => ({ open: vi.fn() }));
vi.mock("../services/realtime/eventStream", () => ({ openEventStream: network.open }));
import { useSSE } from "./useSSE";

class Stream extends EventTarget {
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  close() {}
  send(type: string, value: object) {
    this.dispatchEvent(new MessageEvent(type, { data: JSON.stringify(value) }));
  }
}

const member = {
  id: "ds",
  runtime: "deepseek",
  runner: "headless",
  runtime_state_source: "managed_session",
  enabled: true,
} satisfies Actor;
const working: Actor = {
  ...member,
  running: true,
  effective_working_state: "working",
  effective_working_updated_at: "2026-12-18T04:00:00Z",
  effective_active_task_id: "turn-1",
};
// What the daemon lists once the gate has stopped the member (working_state.rs: a stopped
// member has no working timestamp).
const stoppedFields = {
  running: false,
  effective_working_state: "stopped",
  effective_working_reason: "runner_not_running",
  effective_working_updated_at: null,
  effective_active_task_id: null,
} as const;
const gated: Actor = { ...member, ...stoppedFields, runtime_manual_start_required: true };

const headlessFailure = {
  id: "h-failed",
  type: "headless.turn.failed",
  group_id: "g",
  actor_id: "ds",
  ts: "2026-12-18T04:00:01Z",
  data: { stream_id: "s", turn_id: "turn-1", error: { message: "Authentication failed" } },
};
const deliveryFailure = {
  id: "d-failed",
  kind: "runtime.delivery",
  group_id: "g",
  ts: "2026-12-18T04:00:01Z",
  data: {
    actor_id: "ds",
    source_event_id: "m1",
    state: "failed",
    reason_code: "credential_rejected",
    retryable: true,
  },
};
// The activity publisher writes its own stopped row (actor_activity.rs): stamped when it is
// published and carrying the runner it last saw.
const stoppedActivity = {
  id: "a-stopped",
  kind: "actor.activity",
  group_id: "g",
  ts: "2026-12-18T04:00:03Z",
  data: {
    actors: [
      {
        id: "ds",
        running: false,
        runner_effective: "headless",
        idle_seconds: null,
        effective_working_state: "stopped",
        effective_working_reason: "runner_not_running",
        effective_working_updated_at: "2026-12-18T04:00:03Z",
        effective_active_task_id: null,
      },
    ],
  },
};

// The publisher's row while the session owner cannot be read (working_state.rs).
const unobservableActivity = {
  id: "a-unobservable",
  kind: "actor.activity",
  group_id: "g",
  ts: "2026-12-18T04:00:04Z",
  data: {
    actors: [
      {
        id: "ds",
        effective_working_state: "unknown",
        effective_working_reason: "runtime_owner_unavailable",
        effective_working_updated_at: null,
        effective_active_task_id: null,
        runtime_observation_error: "session owner unavailable",
      },
    ],
  },
};

type Step = "H" | "D" | "L" | "W" | "A" | "U" | "R";

/**
 * Plays one arrival order through the real SSE hook and returns the members shown after each
 * step. H is the failed headless turn, D the failed delivery, A the daemon's stopped activity
 * row (published after H), U its row while the session owner cannot be read, and R a full refresh
 * started before the failure. L answers the oldest
 * open read with the gated member; W answers it with the member still at work, as a read the
 * daemon served before the failure does. Reads still open at the end answer with the gated member.
 */
async function play(steps: Step[]) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const original = useGroupStore.getState();
  refreshActorsInFlight.clear();
  useGroupStore.setState({
    selectedGroupId: "g",
    actors: [working],
    internalRuntimeActorsByGroup: {},
    selectedGroupActorStatusProvisional: false,
    chatByGroup: {},
  });
  const answers: Array<(actors: Actor[]) => void> = [];
  vi.spyOn(api, "fetchActors").mockImplementation(
    () =>
      new Promise((resolve) => {
        answers.push((actors) => resolve({ ok: true, result: { actors } }));
      }),
  );
  const streams: { path: string; stream: Stream }[] = [];
  network.open.mockImplementation((path: string) => {
    const stream = new Stream();
    streams.push({ path, stream });
    return stream;
  });
  let connection: ReturnType<typeof useSSE>;
  function Probe() {
    connection = useSSE({
      activeTabRef: { current: "chat" },
      chatAtBottomRef: { current: true },
      actorsRef: { current: [working] },
    });
    return null;
  }
  const root = createRoot(document.createElement("div"));
  const settle = () => act(async () => await new Promise((resolve) => setTimeout(resolve, 0)));
  try {
    await act(async () => root.render(<Probe />));
    await act(async () => connection.connectStream("g"));
    const stream = (part: string) => streams.find((item) => item.path.includes(part))!.stream;
    const shown: Actor[][] = [];
    for (const step of steps) {
      if (step === "R") {
        await act(async () => void useGroupStore.getState().refreshActors("g"));
      } else if (step === "H") {
        await act(async () => stream("/headless/stream").send("headless", headlessFailure));
      } else if (step === "D") {
        await act(async () => stream("/ledger/stream").send("ledger", deliveryFailure));
      } else if (step === "A") {
        await act(async () =>
          stream("/ledger/stream").send("ledger", { ...stoppedActivity, id: `a-${shown.length}` }),
        );
      } else if (step === "U") {
        await act(async () => stream("/ledger/stream").send("ledger", unobservableActivity));
      } else {
        const answer = answers.shift();
        expect(answer).toBeDefined();
        await act(async () => answer!(step === "W" ? [working] : [gated]));
        await settle();
      }
      shown.push(useGroupStore.getState().actors);
    }
    // Any read the order started still answers with what the daemon now lists.
    await vi.waitFor(async () => {
      while (answers.length) await act(async () => answers.shift()!([gated]));
      await settle();
      expect(refreshActorsInFlight.has("g")).toBe(false);
      expect(answers).toEqual([]);
    });
    shown.push(useGroupStore.getState().actors);
    return shown;
  } finally {
    await act(async () => {
      connection!.cleanup();
      root.unmount();
    });
    useGroupStore.setState(original, true);
    refreshActorsInFlight.clear();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    network.open.mockReset();
  }
}

// From the first gated answer on, every step shows the member stopped with the hint. Checking
// each step, not only the end, keeps a later reload from hiding a wrong "running" in between.
async function expectHintFromGatedAnswer(steps: Step[]) {
  const shown = await play(steps);
  const gatedAnswer = steps.indexOf("L");
  expect(gatedAnswer).toBeGreaterThanOrEqual(0);
  for (const actors of shown.slice(gatedAnswer)) {
    expect(actors).toEqual([
      expect.objectContaining({ running: false, runtime_manual_start_required: true }),
    ]);
  }
}

it.each([
  "H D L",
  "D H L",
  "D L H",
  "D L A",
  "D A L",
  // H arrives last but is older than the activity row.
  "D L A H",
])("shows the manual-start hint after %s", async (order) => {
  await expectHintFromGatedAnswer(order.split(" ") as Step[]);
});

it("keeps the hint when the daemon's stopped row arrives between a stale and a fresh answer", async () => {
  // A full refresh is out when the delivery fails, so the reload waits behind it.
  await expectHintFromGatedAnswer("R D W A L".split(" ") as Step[]);
});

it("reads the list again when the member can be observed again", async () => {
  const shown = await play("D L U A L".split(" ") as Step[]);
  // While the owner cannot be read, the member shows neither a state nor the hint.
  expect(shown[2][0].runtime_manual_start_required).toBeUndefined();
  // The stopped row that follows asks for the list, whose answer brings the hint back.
  expect(shown.at(-1)).toEqual([
    expect.objectContaining({ running: false, runtime_manual_start_required: true }),
  ]);
});
