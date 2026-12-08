import { beforeEach, expect, it, vi } from "vite-plus/test";

const api = vi.hoisted(() => ({
  fetchGroupTerminalStatus: vi.fn(),
  startGroupTerminal: vi.fn(),
  stopGroupTerminal: vi.fn(),
  inviteToGroupTerminal: vi.fn(),
  endGroupTerminalCollab: vi.fn(),
  pauseGroupTerminalAgent: vi.fn(),
  decideGroupTerminalLock: vi.fn(),
  unlockGroupTerminal: vi.fn(),
  clearGroupTerminalPaste: vi.fn(),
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

const collab = (rev: number, patch: Record<string, unknown> = {}) => ({
  rev,
  invited: { kind: "member", actor_id: "peer" },
  paused: false,
  lock: null,
  interrupted_paste_id: null,
  recent_writes: [],
  ...patch,
});
const withCollab = (generation: string, collaboration: unknown) => ({
  ok: true,
  result: { group_id: "g1", running: true, generation, collaboration },
});
const write = (at_ms: number, text: string) => ({ at_ms, action: "run", text, result: "written" });

it("keeps the newer collaboration state when an older revision arrives later", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValue(withCollab("gen-1", collab(3)));
  await useGroupTerminalStore.getState().refresh("g1");
  const { applyCollaboration } = useGroupTerminalStore.getState();
  applyCollaboration("g1", "gen-1", collab(5, { paused: true }));
  applyCollaboration("g1", "gen-1", collab(4, { paused: false }));
  expect(entry()?.collaboration).toMatchObject({ rev: 5, paused: true });
  // Another terminal's state never applies, whatever its revision.
  applyCollaboration("g1", "gen-0", collab(9, { paused: false }));
  expect(entry()?.collaboration).toMatchObject({ rev: 5, paused: true });
});

it("drops the collaboration state of a terminal that was closed or reopened", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValueOnce(withCollab("gen-1", collab(7)));
  await useGroupTerminalStore.getState().refresh("g1");
  api.fetchGroupTerminalStatus.mockResolvedValueOnce(running("gen-2"));
  await useGroupTerminalStore.getState().refresh("g1");
  expect(entry()).toMatchObject({ generation: "gen-2", collaboration: null });
  // The new terminal starts its revisions again.
  useGroupTerminalStore.getState().applyCollaboration("g1", "gen-2", collab(0));
  expect(entry()?.collaboration?.rev).toBe(0);
});

it("marks an input as new only when it arrives after the first state the page read", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValue(
    withCollab("gen-1", collab(1, { recent_writes: [write(10, "ls")] })),
  );
  await useGroupTerminalStore.getState().refresh("g1");
  expect(entry()?.inputSeenAt).toBe(0);
  const { applyCollaboration } = useGroupTerminalStore.getState();
  applyCollaboration("g1", "gen-1", collab(2, { recent_writes: [write(10, "ls")], paused: true }));
  expect(entry()?.inputSeenAt).toBe(0);
  applyCollaboration(
    "g1",
    "gen-1",
    collab(3, { recent_writes: [write(20, "pwd"), write(10, "ls")] }),
  );
  expect(entry()?.inputSeenAt).toBeGreaterThan(0);
});

it("sends each collaboration change for the terminal shown and applies the answer", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValue(withCollab("gen-1", collab(1, { invited: null })));
  await useGroupTerminalStore.getState().refresh("g1");
  api.inviteToGroupTerminal.mockResolvedValue(withCollab("gen-1", collab(2)));
  await useGroupTerminalStore.getState().invite("g1", { kind: "member", actor_id: "peer" });
  expect(api.inviteToGroupTerminal).toHaveBeenCalledWith("g1", "gen-1", {
    kind: "member",
    actor_id: "peer",
  });
  expect(entry()).toMatchObject({ collaborating: false, collaborationFailure: null });
  expect(entry()?.collaboration?.invited).toEqual({ kind: "member", actor_id: "peer" });

  api.decideGroupTerminalLock.mockResolvedValue(withCollab("gen-1", collab(3)));
  await useGroupTerminalStore.getState().decideLock("g1", "req-1", true);
  expect(api.decideGroupTerminalLock).toHaveBeenCalledWith("g1", "gen-1", "req-1", true);
  api.clearGroupTerminalPaste.mockResolvedValue(withCollab("gen-1", collab(4)));
  await useGroupTerminalStore.getState().clearPaste("g1", "41");
  expect(api.clearGroupTerminalPaste).toHaveBeenCalledWith("g1", "gen-1", "41");
});

it("never lets a late collaboration answer bring back an older terminal", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValue(withCollab("gen-1", collab(1)));
  await useGroupTerminalStore.getState().refresh("g1");
  const late = deferred<ReturnType<typeof withCollab>>();
  api.pauseGroupTerminalAgent.mockReturnValue(late.promise);
  const pausing = useGroupTerminalStore.getState().setAgentPaused("g1", true);
  // The terminal is closed and opened again before the pause answers.
  const reopened = withCollab("gen-2", collab(0, { invited: null }));
  api.startGroupTerminal.mockResolvedValue(reopened);
  api.fetchGroupTerminalStatus.mockResolvedValue(reopened);
  await useGroupTerminalStore.getState().start("g1");
  late.resolve(withCollab("gen-1", collab(2, { paused: true })));
  await pausing;
  await Promise.resolve();
  expect(entry()).toMatchObject({ generation: "gen-2", collaborating: false });
  expect(entry()?.collaboration).toMatchObject({ rev: 0, invited: null, paused: false });
});

it("never shows an older terminal's failed change on the terminal opened meanwhile", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValue(withCollab("gen-1", collab(1)));
  await useGroupTerminalStore.getState().refresh("g1");
  const late = deferred<{ ok: false; error: { code: string; message: string } }>();
  api.endGroupTerminalCollab.mockReturnValue(late.promise);
  const ending = useGroupTerminalStore.getState().endCollab("g1");
  const reopened = withCollab("gen-2", collab(0, { invited: null }));
  api.startGroupTerminal.mockResolvedValue(reopened);
  api.fetchGroupTerminalStatus.mockResolvedValue(reopened);
  await useGroupTerminalStore.getState().start("g1");
  late.resolve({ ok: false, error: { code: "group_terminal_closed", message: "Closed." } });
  await ending;
  expect(entry()).toMatchObject({
    generation: "gen-2",
    collaborating: false,
    collaborationFailure: null,
  });
});

it("shows why a collaboration change failed and rereads a terminal that changed", async () => {
  api.fetchGroupTerminalStatus.mockResolvedValue(withCollab("gen-1", collab(1)));
  await useGroupTerminalStore.getState().refresh("g1");
  api.pauseGroupTerminalAgent.mockResolvedValue({
    ok: false,
    error: { code: "group_terminal_changed", message: "The terminal changed." },
  });
  await useGroupTerminalStore.getState().setAgentPaused("g1", true);
  expect(entry()).toMatchObject({
    collaborating: false,
    collaborationFailure: { code: "group_terminal_changed", message: "The terminal changed." },
  });
  expect(api.fetchGroupTerminalStatus).toHaveBeenCalledTimes(2);
  useGroupTerminalStore.getState().dismissCollaborationFailure("g1");
  expect(entry()?.collaborationFailure).toBeNull();
});
