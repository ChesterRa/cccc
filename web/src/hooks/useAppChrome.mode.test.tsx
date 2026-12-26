// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { useAppChrome } from "./useAppChrome";

const mocks = vi.hoisted(() => ({
  ping: vi.fn(),
  session: vi.fn(),
  setAccess: vi.fn(),
  setAdmin: vi.fn(),
  setIdentity: vi.fn(),
}));
vi.mock("../services/api", () => ({ fetchPing: mocks.ping, fetchWebAccessSession: mocks.session }));
vi.mock("../stores", () => ({
  useUIStore: (select: (value: unknown) => unknown) =>
    select({
      canAccessGlobalSettings: null,
      setCanAccessGlobalSettings: mocks.setAccess,
      setIsWebAdmin: mocks.setAdmin,
      setWebIdentityKey: mocks.setIdentity,
    }),
  useGroupStore: { getState: () => ({ runtimeDetectionStatus: "loaded" }) },
  useObservabilityStore: { getState: () => ({ setRuntimeVisibilityFromSession: () => {} }) },
}));

afterEach(() => {
  vi.useRealTimers();
  window.localStorage.clear();
  vi.restoreAllMocks();
});

it("tracks the authenticated administrator separately from bootstrap settings access", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.setAccess.mockClear();
  mocks.setAdmin.mockClear();
  mocks.setIdentity.mockClear();
  mocks.ping.mockResolvedValue({ ok: true, result: { web: { read_only: false } } });
  mocks.session.mockResolvedValue({
    ok: true,
    result: { web_access_session: { is_admin: false, can_access_global_settings: true } },
  });
  const noop = () => {};
  function Harness() {
    useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: noop,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(mocks.setAccess).toHaveBeenLastCalledWith(true);
    expect(mocks.setAdmin).toHaveBeenLastCalledWith(false);
    expect(mocks.setIdentity).toHaveBeenLastCalledWith(null);
    mocks.session.mockResolvedValue({
      ok: true,
      result: {
        web_access_session: {
          is_admin: true,
          can_access_global_settings: true,
          principal_kind: "token",
          user_id: "shared-label",
          token_id: "0123456789abcdef",
        },
      },
    });
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(mocks.setAdmin).toHaveBeenLastCalledWith(true);
    // Drafts follow the credential, not its user_id label.
    expect(mocks.setIdentity).toHaveBeenLastCalledWith("token:0123456789abcdef");
    const successfulProbes = mocks.setAdmin.mock.calls.length;
    const identityWrites = mocks.setIdentity.mock.calls.length;
    const accessWrites = mocks.setAccess.mock.calls.length;
    mocks.session.mockRejectedValueOnce(new Error("offline"));
    await act(async () => window.dispatchEvent(new Event("focus")));
    mocks.session.mockResolvedValue({ ok: false, error: { code: "NETWORK_ERROR" } });
    await act(async () => window.dispatchEvent(new Event("focus")));
    // Coming back before the network does must not hide what this person may use.
    expect(mocks.setAccess).toHaveBeenCalledTimes(accessWrites);
    expect(mocks.setAdmin).toHaveBeenCalledTimes(successfulProbes);
    // A failed probe keeps the confirmed credential instead of pausing or clearing drafts.
    expect(mocks.setIdentity).toHaveBeenCalledTimes(identityWrites);
    mocks.session.mockResolvedValue({ ok: false, error: { code: "unauthorized" } });
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(mocks.setAccess).toHaveBeenLastCalledWith(false);
    expect(mocks.setAdmin).toHaveBeenLastCalledWith(false);
    expect(mocks.setIdentity).toHaveBeenLastCalledWith(null);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("does not expose the mode until ping confirms it, and retries a failed probe", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  mocks.ping.mockReset();
  mocks.session.mockResolvedValue({ ok: true, result: { web_access_session: null } });
  mocks.ping.mockResolvedValueOnce({ ok: false });
  mocks.ping.mockResolvedValueOnce({ ok: true, result: { web: { read_only: true } } });
  const setReadOnly = vi.fn();
  let known = false;
  const noop = () => {};
  function Harness() {
    const value = useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: setReadOnly,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
    });
    known = value.webModeKnown;
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(known).toBe(false);
    expect(setReadOnly).not.toHaveBeenCalled();
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    expect(setReadOnly).toHaveBeenCalledWith(true);
    expect(known).toBe(true);
    expect(mocks.ping).toHaveBeenCalledTimes(2);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
  expect(vi.getTimerCount()).toBe(0);
});

it("lets the bootstrap read answer when the stream first connects, and rechecks on reconnect", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.ping.mockReset();
  mocks.session.mockResolvedValue({ ok: true, result: { web_access_session: null } });
  let answer!: (value: unknown) => void;
  mocks.ping.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
  mocks.ping.mockResolvedValue({ ok: true, result: { web: { read_only: false } } });
  let known = false;
  const noop = () => {};
  function Harness({ status }: { status: "connected" | "connecting" | "disconnected" }) {
    const value = useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: noop,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
      sseStatus: status,
    });
    known = value.webModeKnown;
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness status="connecting" />));
    // The stream connects while the bootstrap read is still out: no second read overtakes it.
    await act(async () => root.render(<Harness status="connected" />));
    expect(mocks.ping).toHaveBeenCalledTimes(1);
    await act(async () => answer({ ok: true, result: { web: { read_only: false } } }));
    expect(known).toBe(true);
    // A later connection can follow a Web restart, so it reads again.
    await act(async () => root.render(<Harness status="disconnected" />));
    await act(async () => root.render(<Harness status="connected" />));
    expect(mocks.ping).toHaveBeenCalledTimes(2);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("rechecks version differences on focus without replaying a dismissed pair", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.ping.mockReset();
  mocks.session.mockResolvedValue({ ok: true, result: { web_access_session: null } });
  const result = (daemon: string) => ({
    ok: true,
    result: { version: "0.4.45", daemon: { version: daemon }, web: { read_only: false } },
  });
  mocks.ping.mockResolvedValue(result("0.4.44"));
  let current: ReturnType<typeof useAppChrome> | undefined;
  const noop = () => {};
  function Harness() {
    current = useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: noop,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(current?.daemonVersionMismatch).toEqual({
      webVersion: "0.4.45",
      daemonVersion: "0.4.44",
    });
    const firstDifference = current?.daemonVersionMismatch;
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(current?.daemonVersionMismatch).toBe(firstDifference);
    await act(async () => current?.dismissDaemonVersionMismatch());
    expect(current?.daemonVersionMismatch).toBeNull();
    expect(window.localStorage.getItem("cccc.daemonVersionMismatch.dismissed")).toBe(
      JSON.stringify(["0.4.45", "0.4.44"]),
    );
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(current?.daemonVersionMismatch).toBeNull();
    mocks.ping.mockResolvedValue(result("0.4.43"));
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(current?.daemonVersionMismatch?.daemonVersion).toBe("0.4.43");
    mocks.ping.mockResolvedValue({ ok: false });
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(current?.daemonVersionMismatch).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("remembers a dismissed version pair across page loads and other tabs", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.ping.mockReset();
  mocks.session.mockResolvedValue({ ok: true, result: { web_access_session: null } });
  mocks.ping.mockResolvedValue({
    ok: true,
    result: { version: "0.4.45", daemon: { version: "0.4.44" }, web: { read_only: false } },
  });
  const key = "cccc.daemonVersionMismatch.dismissed";
  const pair = JSON.stringify(["0.4.45", "0.4.44"]);
  window.localStorage.setItem(key, pair);
  let current: ReturnType<typeof useAppChrome> | undefined;
  const noop = () => {};
  function Harness() {
    current = useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: noop,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(current?.daemonVersionMismatch).toBeNull();
    window.localStorage.setItem(key, JSON.stringify(["0.4.45", "0.4.43"]));
    await act(async () => window.dispatchEvent(new StorageEvent("storage", { key })));
    expect(current?.daemonVersionMismatch?.daemonVersion).toBe("0.4.44");
    window.localStorage.setItem(key, pair);
    await act(async () => window.dispatchEvent(new StorageEvent("storage", { key })));
    expect(current?.daemonVersionMismatch).toBeNull();
    window.localStorage.clear();
    await act(async () => window.dispatchEvent(new StorageEvent("storage", { key: null })));
    expect(current?.daemonVersionMismatch?.daemonVersion).toBe("0.4.44");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("keeps dismissal for the current page if browser storage is unavailable", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.ping.mockReset();
  mocks.session.mockResolvedValue({ ok: true, result: { web_access_session: null } });
  mocks.ping.mockResolvedValue({
    ok: true,
    result: { version: "0.4.45", daemon: { version: "0.4.44" }, web: { read_only: false } },
  });
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("unavailable");
  });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("unavailable");
  });
  let current: ReturnType<typeof useAppChrome> | undefined;
  const noop = () => {};
  function Harness() {
    current = useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: noop,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(current?.daemonVersionMismatch?.daemonVersion).toBe("0.4.44");
    await act(async () => current?.dismissDaemonVersionMismatch());
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(current?.daemonVersionMismatch).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("does not let an older ping overwrite a newer version result", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.ping.mockReset();
  mocks.session.mockResolvedValue({ ok: true, result: { web_access_session: null } });
  const replies: Array<(response: unknown) => void> = [];
  mocks.ping.mockImplementation(() => new Promise((resolve) => replies.push(resolve)));
  let current: ReturnType<typeof useAppChrome> | undefined;
  const noop = () => {};
  function Harness() {
    current = useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: noop,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(replies).toHaveLength(2);
    await act(async () =>
      replies[1]?.({
        ok: true,
        result: { version: "0.4.45", daemon: { version: "0.4.44" }, web: { read_only: false } },
      }),
    );
    expect(current?.daemonVersionMismatch?.daemonVersion).toBe("0.4.44");
    await act(async () =>
      replies[0]?.({
        ok: true,
        result: { version: "0.4.45", daemon: { version: "0.4.45" }, web: { read_only: false } },
      }),
    );
    expect(current?.daemonVersionMismatch?.daemonVersion).toBe("0.4.44");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("ignores a session answer that lands after the view was replaced by a sign-in prompt", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.setIdentity.mockClear();
  mocks.ping.mockResolvedValue({ ok: true, result: { web: { read_only: false } } });
  let answer: (value: unknown) => void = () => {};
  mocks.session.mockReturnValue(
    new Promise((resolve) => {
      answer = resolve;
    }),
  );
  const noop = () => {};
  function Harness() {
    useAppChrome({
      parseUrlDeepLink: noop,
      refreshGroups: noop,
      setWebReadOnly: noop,
      setSmallScreen: noop,
      showError: noop,
      setDirSuggestions: noop,
      groupEditOpen: false,
      addActorOpen: false,
      editingActor: null,
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  await act(async () => root.render(<Harness />));
  await act(async () => root.unmount());
  host.remove();
  // The read was sent with the previous credential; the page has moved on since.
  await act(async () =>
    answer({
      ok: true,
      result: {
        web_access_session: {
          is_admin: true,
          principal_kind: "token",
          token_id: "aaaaaaaaaaaaaaaa",
        },
      },
    }),
  );
  expect(mocks.setIdentity).not.toHaveBeenCalled();
});
