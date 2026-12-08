import { beforeEach, expect, it, vi } from "vite-plus/test";

const api = vi.hoisted(() => ({
  fetchGroupTerminalStatus: vi.fn(),
  startGroupTerminal: vi.fn(),
  stopGroupTerminal: vi.fn(),
}));
vi.mock("../../services/api/groupTerminal", () => api);

import { EXITED_AT_START, useGroupTerminalStore } from "./groupTerminalStore";

const running = (generation: string) => ({
  ok: true,
  result: { group_id: "g1", running: true, generation },
});
const closed = { ok: true, result: { group_id: "g1", running: false, generation: null } };
const entry = () => useGroupTerminalStore.getState().byGroup.g1;

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => (resolve = done));
  return { promise, resolve };
}

beforeEach(() => {
  vi.clearAllMocks();
  useGroupTerminalStore.setState({ byGroup: {} });
});

it("reads the status without starting a shell", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValue(closed);
  await useGroupTerminalStore.getState().refresh("g1");
  expect(entry()).toMatchObject({ loaded: true, running: false, generation: null });
  expect(api.startGroupTerminal).not.toHaveBeenCalled();
});

it("keeps an open's result when a status read that started earlier answers later", async () => {
  const read = deferred<typeof closed>();
  api.fetchGroupTerminalStatus.mockReturnValue(read.promise);
  api.startGroupTerminal.mockResolvedValue(running("gen-1"));
  const refresh = useGroupTerminalStore.getState().refresh("g1");
  await useGroupTerminalStore.getState().start("g1");
  read.resolve(closed);
  await refresh;
  expect(entry()).toMatchObject({ running: true, generation: "gen-1", pending: null });
});

it("applies only the latest of overlapping status reads", async () => {
  const older = deferred<ReturnType<typeof running>>();
  const newer = deferred<ReturnType<typeof running>>();
  api.fetchGroupTerminalStatus
    .mockReturnValueOnce(older.promise)
    .mockReturnValueOnce(newer.promise);
  const first = useGroupTerminalStore.getState().refresh("g1");
  const second = useGroupTerminalStore.getState().refresh("g1");
  newer.resolve(running("gen-new"));
  await second;
  older.resolve(running("gen-old"));
  await first;
  expect(entry()?.generation).toBe("gen-new");
});

it("says so when the first status read fails, and keeps a known state after a later failure", async () => {
  const failed = { ok: false, error: { code: "daemon_unavailable", message: "down" } };
  api.fetchGroupTerminalStatus.mockResolvedValueOnce(failed);
  await useGroupTerminalStore.getState().refresh("g1");
  expect(entry()).toMatchObject({ loaded: false, failure: { action: "status", message: "down" } });

  api.fetchGroupTerminalStatus.mockResolvedValueOnce(running("gen-1"));
  await useGroupTerminalStore.getState().refresh("g1");
  expect(entry()).toMatchObject({ loaded: true, running: true, failure: null });

  api.fetchGroupTerminalStatus.mockResolvedValueOnce(failed);
  await useGroupTerminalStore.getState().refresh("g1");
  expect(entry()).toMatchObject({
    loaded: true,
    running: true,
    generation: "gen-1",
    failure: null,
  });
});

it("shows a failed open until the next attempt", async () => {
  api.startGroupTerminal.mockResolvedValue({
    ok: false,
    error: { code: "runtime_start_busy", message: "busy" },
  });
  await useGroupTerminalStore.getState().start("g1");
  expect(entry()).toMatchObject({
    running: false,
    pending: null,
    failure: { action: "start", code: "runtime_start_busy" },
  });
});

it("says so when the shell has already ended by the time the open answers", async () => {
  api.startGroupTerminal.mockResolvedValue(closed);
  await useGroupTerminalStore.getState().start("g1");
  expect(entry()).toMatchObject({
    loaded: true,
    running: false,
    pending: null,
    failure: { action: "start", code: EXITED_AT_START },
  });
});

it("rereads the status when a close names a terminal someone has reopened", async () => {
  api.stopGroupTerminal.mockResolvedValue({
    ok: false,
    error: { code: "group_terminal_changed", message: "changed" },
  });
  api.fetchGroupTerminalStatus.mockResolvedValue(running("gen-2"));
  await useGroupTerminalStore.getState().stop("g1", "gen-1");
  await vi.waitFor(() => expect(entry()?.generation).toBe("gen-2"));
  expect(entry()?.failure).toMatchObject({ action: "stop", code: "group_terminal_changed" });
});

it("keeps a brought command per Group until it is pasted or discarded", () => {
  useGroupTerminalStore.getState().prepare("g1", "npm test");
  expect(entry()?.prepared).toBe("npm test");
  expect(useGroupTerminalStore.getState().byGroup.g2).toBeUndefined();
  useGroupTerminalStore.getState().discardPrepared("g1");
  expect(entry()?.prepared).toBeNull();
});
