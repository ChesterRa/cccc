// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import * as api from "../../services/api";
import type { LedgerEvent, Task } from "../../types";
import { useTaskReferenceIndex } from "./useTaskReferenceIndex";

vi.mock("../../services/api", () => ({ fetchTasksByIds: vi.fn() }));

const task = (id: string, title: string): Task => ({ id, title });
const event = (id: string): LedgerEvent => ({
  data: { refs: [{ kind: "task_ref", task_id: id }] },
});

function Probe({ events, seedTasks }: { events: LedgerEvent[]; seedTasks: Task[] }) {
  const index = useTaskReferenceIndex({
    groupId: "g-test",
    events,
    tasksVersion: "tasksv:2",
    seedTasks,
  });
  return <div>{`${index.get("T001")?.title}|${index.get("T101")?.title}`}</div>;
}

describe("useTaskReferenceIndex", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  const fetchByIds = vi.mocked(api.fetchTasksByIds);

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.useFakeTimers();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    fetchByIds.mockReset();
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.useRealTimers();
  });

  it("keeps failed-batch cache entries and retries the incomplete refresh", async () => {
    const ids = Array.from({ length: 101 }, (_, index) => `T${String(index + 1).padStart(3, "0")}`);
    const events = ids.map(event);
    const seedTasks = ids.map((id) => task(id, `old-${id}`));
    let request = 0;
    fetchByIds.mockImplementation(async (_groupId, batch) => {
      request += 1;
      if (request === 2) {
        return { ok: false, error: { code: "temporary", message: "retry" } };
      }
      return {
        ok: true,
        result: { tasks: batch.map((id) => task(id, `new-${id}`)), tasksVersion: "tasksv:2" },
      };
    });

    await act(async () => root.render(<Probe events={events} seedTasks={seedTasks} />));

    expect(fetchByIds).toHaveBeenCalledTimes(2);
    expect(host.textContent).toBe("new-T001|old-T101");

    await act(async () => vi.advanceTimersByTimeAsync(1_000));

    expect(fetchByIds).toHaveBeenCalledTimes(4);
    expect(host.textContent).toBe("new-T001|new-T101");
  });

  it("does not abort an in-flight task lookup for unrelated ledger events", async () => {
    const seedTasks: Task[] = [];
    let resolveRequest:
      | ((value: Awaited<ReturnType<typeof api.fetchTasksByIds>>) => void)
      | undefined;
    fetchByIds.mockImplementation(
      (_groupId, batch) =>
        new Promise((resolve) => {
          resolveRequest = resolve;
          expect(batch).toEqual(["T001"]);
        }),
    );

    await act(async () => root.render(<Probe events={[event("T001")]} seedTasks={seedTasks} />));
    const signal = fetchByIds.mock.calls[0]?.[2];
    expect(fetchByIds).toHaveBeenCalledTimes(1);
    expect(signal?.aborted).toBe(false);

    const unrelated = { data: { text: "unrelated chat" } } as LedgerEvent;
    await act(async () =>
      root.render(<Probe events={[event("T001"), unrelated]} seedTasks={seedTasks} />),
    );

    expect(fetchByIds).toHaveBeenCalledTimes(1);
    expect(signal?.aborted).toBe(false);

    await act(async () => {
      resolveRequest?.({
        ok: true,
        result: { tasks: [task("T001", "loaded")], tasksVersion: "tasksv:2" },
      });
      await Promise.resolve();
    });
    expect(host.textContent).toBe("loaded|undefined");
  });

  it("caches confirmed-absent IDs within the same version and skips inbound copies", async () => {
    const groupTaskIndex = {
      ready: true,
      byId: new Map([["T042", { id: "T042", title: "Active", status: "active" }]]),
    };
    fetchByIds.mockImplementation(async (_groupId, batch) => ({
      ok: true,
      result: {
        tasks: batch.includes("T100") ? [task("T100", "Archived")] : [],
        tasksVersion: "tasksv:1",
      },
    }));

    function BodyProbe({ events, version }: { events: LedgerEvent[]; version: string }) {
      const map = useTaskReferenceIndex({
        groupId: "g-test",
        events,
        tasksVersion: version,
        groupTaskIndex,
      });
      return <div>{map.get("T100")?.title || "none"}</div>;
    }

    const baseEvents: LedgerEvent[] = [
      { kind: "chat.message", data: { text: "Check T042, t100 and missing T999" } },
      {
        kind: "chat.message",
        by: "peer",
        data: {
          src_group_id: "g-other",
          text: "Foreign T555",
          refs: [{ kind: "task_ref", task_id: "T556" }],
        },
      },
      { kind: "chat.message", by: "group_bridge:old", data: { text: "Legacy bridge T557" } },
    ];

    await act(async () => root.render(<BodyProbe events={baseEvents} version="tasksv:1" />));
    // T042 is already in groupTaskIndex, foreign T555/T556/T557 are excluded -> only T100 & T999 fetched.
    expect(fetchByIds).toHaveBeenCalledTimes(1);
    expect(fetchByIds).toHaveBeenLastCalledWith(
      "g-test",
      ["T100", "T999"],
      expect.any(AbortSignal),
    );
    expect(host.textContent).toBe("Archived");

    // Another event mentions T998 -> T999 was confirmed absent in tasksv:1, so only T998 is fetched.
    await act(async () =>
      root.render(
        <BodyProbe
          events={[...baseEvents, { kind: "chat.message", data: { text: "Also T998" } }]}
          version="tasksv:1"
        />,
      ),
    );
    expect(fetchByIds).toHaveBeenCalledTimes(2);
    expect(fetchByIds).toHaveBeenLastCalledWith("g-test", ["T998"], expect.any(AbortSignal));

    // Version bumps -> absent cache resets and re-checks.
    await act(async () =>
      root.render(
        <BodyProbe
          events={[...baseEvents, { kind: "chat.message", data: { text: "Also T998" } }]}
          version="tasksv:2"
        />,
      ),
    );
    expect(fetchByIds).toHaveBeenCalledTimes(3);
    expect(fetchByIds).toHaveBeenLastCalledWith(
      "g-test",
      ["T100", "T998", "T999"],
      expect.any(AbortSignal),
    );
  });

  it("does not expose the previous group's tasks on the first render after a group switch", async () => {
    fetchByIds.mockResolvedValueOnce({
      ok: true,
      result: { tasks: [task("T001", "Group A task")], tasksVersion: "tasksv:1" },
    });

    const firstFrameTitles: string[] = [];
    function SwitchProbe({ groupId }: { groupId: string }) {
      const map = useTaskReferenceIndex({
        groupId,
        events: [event("T001")],
        tasksVersion: "tasksv:1",
      });
      firstFrameTitles.push(`${groupId}:${map.get("T001")?.title ?? "empty"}`);
      return null;
    }

    await act(async () => root.render(<SwitchProbe groupId="g-a" />));
    expect(firstFrameTitles.at(-1)).toBe("g-a:Group A task");

    fetchByIds.mockImplementationOnce(() => new Promise(() => {}));
    const beforeSwitch = firstFrameTitles.length;
    await act(async () => root.render(<SwitchProbe groupId="g-b" />));
    expect(firstFrameTitles[beforeSwitch]).toBe("g-b:empty");
  });
});
