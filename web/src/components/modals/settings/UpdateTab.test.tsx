// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { UpdateTab } from "./UpdateTab";
import { usePageOutdated } from "../../../stores/usePageOutdated";
import { usePendingPageWork } from "../../../stores/usePendingPageWork";
import * as api from "../../../services/api";
import type { KeepRefusal, UpdateCheck, UpdateStatus } from "../../../services/api";

vi.mock("../../../services/api", () => ({
  fetchUpdateStatus: vi.fn(),
  checkForUpdate: vi.fn(),
  startUpdate: vi.fn(),
  setAutomaticUpdateCheck: vi.fn(),
}));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, unknown>) =>
      values ? `${key} ${JSON.stringify(values)}` : key,
    i18n: { language: "en" },
  }),
}));

const status = (over: Partial<UpdateStatus> = {}, local_restart = false) => ({
  ok: true as const,
  result: {
    status: { current: "0.4.58", installation: "standalone", last: null, ...over },
    in_place: true,
    local_restart,
  },
});
const newer: UpdateCheck = {
  current: "0.4.58",
  channel: "stable",
  installation: "standalone",
  latest: "0.4.59",
  status: "newer",
  failure: null,
  release_notes_url: "https://github.com/ChesterRa/cccc/releases/tag/v0.4.59",
  command: "cccc update --channel stable",
  local: null,
};

let root: ReturnType<typeof createRoot>, host: HTMLDivElement;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.clearAllMocks();
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status());
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
});

const render = () => act(async () => root.render(<UpdateTab />));
const text = () => host.textContent || "";
const button = (label: string) =>
  [...host.querySelectorAll("button")].find((element) => element.textContent === label);
const click = (label: string) =>
  act(async () => {
    const target = button(label);
    if (!target) throw new Error(`no button ${label}`);
    target.click();
  });

it("opens with local facts only and asks release discovery once per click", async () => {
  await render();
  expect(api.fetchUpdateStatus).toHaveBeenCalledTimes(1);
  expect(api.checkForUpdate).not.toHaveBeenCalled();
  expect(text()).toContain("0.4.58");

  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: { check: newer, in_place: true, local_restart: false },
  });
  await click("update.check");
  expect(api.checkForUpdate).toHaveBeenCalledTimes(1);
  expect(text()).toContain("0.4.59");
  expect(host.querySelector("a")?.getAttribute("href")).toBe(newer.release_notes_url);
});

it("checks from a notice once and waits for confirmation of the fresh version", async () => {
  const consumed = vi.fn();
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({
      automatic: { enabled: true, disabled_by_environment: false, available: null, notice: null },
    }),
  );
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: { check: { ...newer, latest: "0.4.61" }, in_place: true, local_restart: false },
  });
  const open = () =>
    act(async () =>
      root.render(<UpdateTab releaseCheckRequest={17} onReleaseCheckConsumed={consumed} />),
    );
  await open();
  await open();
  expect(api.checkForUpdate).toHaveBeenCalledTimes(1);
  expect(consumed).toHaveBeenCalledTimes(1);
  expect(text()).toContain('update.confirmText {"version":"0.4.61"}');
  // The decision comes first; how often CCCC looks for releases follows it.
  const decision = button("update.updateAndRestart");
  const automatic = host.querySelector('[role="switch"]');
  expect(
    decision!.compareDocumentPosition(automatic!) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(api.startUpdate).not.toHaveBeenCalled();
  await click("common:cancel");
  expect(api.startUpdate).not.toHaveBeenCalled();
});

it("uses the pip command from the new check and never offers an in-place update", async () => {
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: {
        ...newer,
        installation: "pip",
        command: 'python -m pip install --upgrade "cccc-pair==0.4.59"',
      },
      in_place: false,
      local_restart: false,
    },
  });
  await act(async () => root.render(<UpdateTab releaseCheckRequest={1} />));
  expect(api.checkForUpdate).toHaveBeenCalledTimes(1);
  expect(text()).toContain("cccc-pair==0.4.59");
  expect(button("update.updateNow")).toBeUndefined();
  expect(api.startUpdate).not.toHaveBeenCalled();
});

it("tells a source build how to install the release, also at the same version", async () => {
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({ installation: "unmanaged", source_build: true }),
  );
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: {
        ...newer,
        installation: "unmanaged",
        latest: "0.4.58",
        status: "current",
        command: null,
        install_command: "install the release",
      },
      in_place: false,
      local_restart: true,
    },
  });
  await render();
  expect(text()).toContain("update.sourceBuild");
  await click("update.check");
  expect(text()).toContain("update.installRelease");
  expect(text()).toContain("install the release");
  expect(text()).toContain("update.installReleaseAfter");
  expect(text()).not.toContain("update.upToDate");
  expect(button("update.updateNow")).toBeUndefined();
});

it("turns off automatic checking with the instance preference and keeps manual checks", async () => {
  const automatic = {
    enabled: true,
    disabled_by_environment: false,
    available: null,
    notice: null,
  };
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({ automatic }));
  vi.mocked(api.setAutomaticUpdateCheck).mockResolvedValue({
    ok: true,
    result: { automatic: { ...automatic, enabled: false } },
  });
  await render();
  const control = host.querySelector<HTMLInputElement>('[role="switch"]');
  expect(control?.checked).toBe(true);
  await act(async () => control?.click());
  expect(api.setAutomaticUpdateCheck).toHaveBeenCalledWith(false);
  expect(control?.checked).toBe(false);
  expect(button("update.check")?.disabled).toBe(false);
  expect(api.checkForUpdate).not.toHaveBeenCalled();
});

it("explains the missing automatic toggle when the installation cannot schedule checks", async () => {
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status());
  await render();
  expect(text()).toContain("update.automaticUnavailable");
  expect(host.querySelector('[role="switch"]')).toBeNull();
  expect(button("update.check")?.disabled).toBe(false);
});

it("hides the unavailable note when automatic checking exists", async () => {
  const automatic = {
    enabled: true,
    disabled_by_environment: false,
    available: null,
    notice: null,
  };
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({ automatic }));
  await render();
  expect(text()).not.toContain("update.automaticUnavailable");
  expect(host.querySelector('[role="switch"]')).not.toBeNull();
});

it("shows a failed check as failed, never as up to date", async () => {
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: {
        ...newer,
        latest: null,
        status: null,
        release_notes_url: null,
        command: null,
        failure: "timed out",
      },
      in_place: true,
      local_restart: false,
    },
  });
  await render();
  await click("update.check");
  expect(text()).toContain('update.checkFailed {"reason":"timed out"}');
  expect(text()).not.toContain("update.upToDate");
  expect(button("update.updateNow")).toBeUndefined();
});

it("updates after one confirmation and shows this update's result when CCCC is back", async () => {
  vi.useFakeTimers();
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: { check: newer, in_place: true, local_restart: false },
  });
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: true,
    result: { accepted: true, transaction: "txn", mode: "restart" },
  });
  await render();
  await click("update.check");
  await click("update.updateNow");
  expect(api.startUpdate).not.toHaveBeenCalled();
  expect(text()).toContain('update.confirmText {"version":"0.4.59"}');
  await click("update.updateAndRestart");
  expect(api.startUpdate).toHaveBeenCalledTimes(1);
  expect(api.startUpdate).toHaveBeenCalledWith({ source: "release", version: "0.4.59" }, "restart");
  expect(text()).toContain('update.updating {"version":"0.4.59"}');

  // While CCCC is away, and after it is back with an older result, the page keeps waiting.
  vi.mocked(api.fetchUpdateStatus).mockResolvedValueOnce({
    ok: false,
    error: { code: "NETWORK_ERROR", message: "Failed to fetch" },
  });
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain("update.updating");
  const result = {
    transaction: "txn",
    from_version: "0.4.58",
    to_version: "0.4.59",
    mode: "restart",
    result: "installed",
    stage: null,
    reason: null,
    finished_at: "2026-11-17T08:00:00Z",
  };
  vi.mocked(api.fetchUpdateStatus).mockResolvedValueOnce(
    status({ last: { ...result, transaction: "earlier" } }),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain("update.updating");
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({ current: "0.4.59", last: result }));
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).not.toContain("update.updating");
  expect(text()).toContain('update.last.installed {"from":"0.4.58","to":"0.4.59","reason":"—"}');
});

const installed = (over: Record<string, unknown> = {}) => ({
  transaction: "txn",
  from_version: "0.4.58",
  to_version: "0.4.59",
  mode: "restart",
  result: "installed",
  stage: null,
  reason: null,
  finished_at: "2026-11-17T08:00:00Z",
  ...over,
});

async function confirmUpdate() {
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: { check: newer, in_place: true, local_restart: false },
  });
  await render();
  await click("update.check");
  await click("update.updateNow");
  await click("update.updateAndRestart");
}

it("offers the refresh beside the result, which covers the notice at the top", async () => {
  const reload = vi.spyOn(window.location, "reload").mockImplementation(() => {});
  const confirm = vi.fn().mockReturnValue(false);
  vi.stubGlobal("confirm", confirm);
  let drafts = true;
  try {
    usePendingPageWork.setState({ settingsMayBeUnsaved: () => drafts });
    await act(async () => root.render(<UpdateTab />));
    expect(button("layout:webUpdateReload")).toBeUndefined();
    vi.mocked(api.checkForUpdate).mockResolvedValue({
      ok: true,
      result: { check: newer, in_place: true, local_restart: false, release_keep: true },
    });
    await act(async () => usePageOutdated.setState({ outdated: true }));
    await click("update.check");
    await click("update.updateNow");
    // While a choice is open, that choice is the only one asked for.
    expect(button("layout:webUpdateReload")).toBeUndefined();
    await click("common:cancel");
    expect(text()).toContain("layout:webUpdateAvailable");
    // Another section may hold an unsaved field: declining keeps it.
    await click("layout:webUpdateReload");
    expect(confirm).toHaveBeenCalledExactlyOnceWith("layout:webUpdateReloadConfirm");
    expect(reload).not.toHaveBeenCalled();
    drafts = false;
    await click("layout:webUpdateReload");
    expect(confirm).toHaveBeenCalledOnce();
    expect(reload).toHaveBeenCalledOnce();
  } finally {
    vi.unstubAllGlobals();
    usePageOutdated.setState({ outdated: false });
    usePendingPageWork.setState({ settingsMayBeUnsaved: undefined });
    reload.mockRestore();
  }
});

it("offers keeping agents through a release update when the host can, checked once downloaded", async () => {
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: { check: newer, in_place: true, local_restart: false, release_keep: true },
  });
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: true,
    result: { accepted: true, transaction: "txn", mode: "keep" },
  });
  await render();
  await click("update.check");
  await click("update.updateNow");
  // The sentence names the choices by the labels on their buttons.
  expect(text()).toContain(
    'update.confirmKeep {"version":"0.4.59","keep":"update.keepAndUpdate","restart":"update.updateAndRestart"}',
  );
  expect(button("update.updateAndRestart")).toBeDefined();
  expect(button("update.updateNow")).toBeUndefined();
  await click("update.keepAndUpdate");
  expect(api.startUpdate).toHaveBeenCalledWith({ source: "release", version: "0.4.59" }, "keep");
});

it("offers the same keep choice for a restart into a rebuilt program", async () => {
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: { ...rebuilt({ allowed: true, refusals: [] }), installation: "standalone" },
      in_place: true,
      local_restart: true,
    },
  });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({}, true));
  await render();
  await click("update.restart");
  expect(button("update.keepAgents")?.disabled).toBe(false);
  expect(text()).toContain('update.terminalsEndOnRestart {"restart":"update.restartAgents"}');
});

it("says when agents meant to keep running were not checked after the update stopped CCCC", async () => {
  const kept = (over: Record<string, unknown>) =>
    status({
      last: installed({
        mode: "keep",
        agents: {
          state: "not_observed",
          reattached: [],
          restarted: [],
          not_back: [],
          unconfirmed: [],
        },
        ...over,
      }),
    });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    kept({ result: "abandoned", stage: "stop", reason: "fixture" }),
  );
  await render();
  expect(text()).toContain("update.agents.notObserved");

  // Nothing stopped, so there is nothing to check.
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    kept({ result: "not_started", stage: "keep", reason: "fixture" }),
  );
  root.unmount();
  root = createRoot(host);
  await render();
  expect(text()).not.toContain("update.agents.notObserved");
});

it("names the Group terminals an update kept, by their Group", async () => {
  const terminal = (group_id: string, title: string | null) => ({
    group_id,
    generation: "s1",
    owner_id: "o1",
    title,
  });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({
      last: installed({
        mode: "keep",
        agents: {
          state: "unconfirmed",
          reattached: [],
          restarted: [],
          not_back: [],
          unconfirmed: [],
          group_terminals: {
            retained: [terminal("g_same", "Night shift")],
            not_back: [],
            unconfirmed: [terminal("g_unsure", null)],
          },
        },
      }),
    }),
  );
  await render();
  expect(text()).toContain('update.agents.terminalsRetained {"names":"Night shift"}');
  expect(text()).toContain('update.agents.terminalsUnconfirmed {"names":"g_unsure"}');
  expect(text()).not.toContain("update.agents.terminalsNotBack");
  // How to move the kept terminals to the new build follows their row, once.
  const shown = text();
  expect(shown.split(terminalsHint)).toHaveLength(2);
  expect(shown.indexOf('update.agents.terminalsRetained {"names":"Night shift"}')).toBeLessThan(
    shown.indexOf(terminalsHint),
  );
  expect(shown.indexOf(terminalsHint)).toBeLessThan(
    shown.indexOf('update.agents.terminalsUnconfirmed {"names":"g_unsure"}'),
  );
});

const terminalsHint =
  'update.agents.terminalsRetainedHint {"close":"chat:groupTerminal.close","open":"chat:groupTerminal.open"}';
const agentsHint = "update.agents.reattachedHint";

it.each([
  [
    "a local restart to another version",
    true,
    { result: "restarted", from_version: "0.4.80", to_version: "0.4.81" },
  ],
  [
    "a restart of the same version",
    false,
    { result: "restarted", from_version: "0.4.81", to_version: "0.4.81" },
  ],
  ["an update with no earlier version", false, { from_version: null }],
  ["an update that stopped agents", false, { mode: "restart" }],
  ["an update that never started", false, { result: "not_started" }],
  ["an abandoned update", false, { result: "abandoned" }],
  ["an update not yet confirmed", false, { result: "unconfirmed" }],
  ["agents kept by recovery", false, { result: "kept" }],
  ["an undone update", false, { result: "undone" }],
  ["an update that kept nothing", false, { retained: [], reattached: [] }],
] as const)(
  "after %s, the hints on what was kept running show: %s",
  async (_case, hinted, over) => {
    const terminal = (group_id: string, title: string | null) => ({
      group_id,
      generation: "s1",
      owner_id: "o1",
      title,
    });
    const member = { group_id: "g_same", actor_id: "peer-1", title: "Reviewer" };
    const {
      retained = [terminal("g_same", "Night shift")],
      reattached = [member],
      ...record
    } = over as Record<string, unknown> & {
      retained?: ReturnType<typeof terminal>[];
      reattached?: (typeof member)[];
    };
    vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
      status({
        last: installed({
          mode: "keep",
          ...record,
          agents: {
            state: "observed",
            reattached,
            restarted: [],
            not_back: [],
            unconfirmed: [],
            group_terminals: { retained, not_back: [], unconfirmed: [terminal("g_unsure", null)] },
          },
        }),
      }),
    );
    await render();
    // What was kept is still named, so a missing hint is this rule's doing.
    if (retained.length > 0) {
      expect(text()).toContain('update.agents.terminalsRetained {"names":"Night shift"}');
      expect(text()).toContain('update.agents.reattached {"names":"Reviewer"}');
    }
    if (hinted) {
      expect(text()).toContain(`update.agents.reattached {"names":"Reviewer"}${agentsHint}`);
      expect(text()).toContain(terminalsHint);
    } else {
      expect(text()).not.toContain(agentsHint);
      expect(text()).not.toContain("update.agents.terminalsRetainedHint");
    }
  },
);

it("a lost answer waits for a result recorded after the start, never an earlier one", async () => {
  vi.useFakeTimers();
  const earlier = installed({
    transaction: "earlier",
    from_version: "0.4.57",
    to_version: "0.4.58",
  });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({ last: earlier }));
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: false,
    error: { code: "NETWORK_ERROR", message: "Failed to fetch" },
  });
  await confirmUpdate();
  expect(text()).toContain('update.lost {"version":"0.4.59"}');
  expect(text()).not.toContain("update.rejected");

  // The old CCCC still answers with the earlier result: that is not this update's.
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain("update.lost");

  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({ current: "0.4.59", last: installed({ transaction: "new" }) }),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).not.toContain("update.lost");
  expect(text()).toContain('update.last.installed {"from":"0.4.58","to":"0.4.59","reason":"—"}');
});

it("only CCCC's own error reads as the update not starting", async () => {
  vi.useFakeTimers();
  // A proxy's error page and an empty answer did not come from CCCC.
  for (const answer of [
    { ok: false as const, error: { code: "HTTP_ERROR", message: "Server returned 524" } },
    { ok: true as const, result: {} as never },
  ]) {
    vi.mocked(api.startUpdate).mockResolvedValue(answer);
    await confirmUpdate();
    expect(text()).toContain("update.lost");
    expect(text()).not.toContain("update.rejected");
    await act(async () => root.unmount());
    root = createRoot(host);
  }

  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: false,
    error: { code: "update_busy", message: "another update holds this CCCC" },
  });
  await confirmUpdate();
  expect(text()).toContain('update.rejected {"reason":"another update holds this CCCC"}');
});

it("past the patience it says whether CCCC answers, and keeps waiting for the result", async () => {
  vi.useFakeTimers();
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: true,
    result: { accepted: true, transaction: "txn", mode: "restart" },
  });
  await confirmUpdate();
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue({
    ok: false,
    error: { code: "NETWORK_ERROR", message: "Failed to fetch" },
  });
  await act(async () => vi.advanceTimersByTimeAsync(5 * 60 * 1000 + 2000));
  expect(text()).toContain('update.notBack {"version":"0.4.59"}');

  // Back, but with no result for this update: say so instead of "not back".
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({ current: "0.4.59" }));
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain('update.noResult {"version":"0.4.59"}');
  expect(button("update.check")?.disabled).toBe(false);

  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({ current: "0.4.59", last: installed() }),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).not.toContain("update.noResult");
  expect(text()).toContain("update.last.installed");
});

it("names the command when this CCCC cannot replace itself", async () => {
  const pip = {
    ...newer,
    installation: "pip",
    command: 'python -m pip install --upgrade "cccc-pair==0.4.59"',
  };
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: { check: pip, in_place: false, local_restart: false },
  });
  await render();
  await click("update.check");
  expect(text()).toContain("update.byPip");
  expect(host.querySelector("code")?.textContent).toBe(pip.command);
  expect(text()).toContain("update.byHandAfter");
  expect(button("update.updateNow")).toBeUndefined();
});

it("reports a local check failure independently of release discovery", async () => {
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({}, true));
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: { ...newer, local: { state: "unreadable", reason: "cannot check itself" } },
      in_place: true,
      local_restart: true,
    },
  });
  await render();
  await click("update.restart");
  expect(api.checkForUpdate).toHaveBeenCalledExactlyOnceWith("local");
  expect(text()).toContain('update.localUnreadable {"reason":"cannot check itself"}');
  expect(text()).not.toContain("update.builtAt");
  expect(button("update.keepAgents")).toBeUndefined();

  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: { ...newer, local: { state: "incompatible", version: "0.4.57" } },
      in_place: true,
      local_restart: true,
    },
  });
  await click("update.restart");
  expect(text()).toContain('update.localIncompatible {"version":"0.4.57"}');
  expect(button("update.keepAgents")).toBeUndefined();
});

const rebuilt = (keep: { allowed: boolean; refusals: KeepRefusal[] }): UpdateCheck => ({
  ...newer,
  installation: "unmanaged",
  command: null,
  local: {
    state: "rebuilt",
    version: "0.4.58",
    source_id: "b".repeat(64),
    built_at: "2026-11-17T09:40:00Z",
    token: "fixture-token",
    keep,
  },
});

it("restarts into a rebuilt program after one choice, keeping agents when allowed", async () => {
  vi.useFakeTimers();
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: { ...rebuilt({ allowed: true, refusals: [] }), installation: "standalone" },
      in_place: true,
      local_restart: true,
    },
  });
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: true,
    result: { accepted: true, transaction: "local-txn", mode: "keep" },
  });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({}, true));
  await render();
  await click("update.restart");
  expect(api.startUpdate).not.toHaveBeenCalled();
  expect(text()).toContain("update.confirmLocal");
  expect(api.checkForUpdate).toHaveBeenCalledExactlyOnceWith("local");
  expect(button("update.check")?.disabled).toBe(true);
  expect(button("update.keepAgents")?.disabled).toBe(false);
  await click("update.keepAgents");
  expect(api.startUpdate).toHaveBeenCalledWith(
    { source: "local", version: "0.4.58", token: "fixture-token", source_id: "b".repeat(64) },
    "keep",
  );
  expect(text()).toContain('update.restartingLocal {"version":"0.4.58"}');

  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({
      last: {
        transaction: "local-txn",
        from_version: "0.4.58",
        to_version: "0.4.58",
        mode: "keep",
        result: "restarted",
        stage: null,
        reason: null,
        finished_at: "2026-11-17T09:45:00Z",
      },
    }),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).not.toContain("update.restartingLocal");
  expect(text()).toContain('update.last.restarted {"from":"0.4.58","to":"0.4.58","reason":"—"}');
});

it("shows why agents cannot keep running and opens the named member on request", async () => {
  const openMember = vi.fn();
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: rebuilt({
        allowed: false,
        refusals: [
          {
            code: "fixture_unknown_code",
            group_id: "g_1",
            actor_id: "peer",
            owner_id: null,
            display_name: "Peer",
            message: "CCCC cannot confirm Peer's tools.",
          },
          {
            code: "mcp_not_observed",
            group_id: "g_1",
            actor_id: "lead",
            owner_id: null,
            display_name: "Build / Lead",
            message: "fixture sentence the page does not show",
          },
          {
            code: "owner_unreachable",
            group_id: null,
            actor_id: null,
            owner_id: "fixture-owner",
            display_name: null,
            message: "fixture sentence the page does not show",
          },
          {
            code: "runtime_not_covered",
            group_id: "g_1",
            actor_id: "reviewer",
            owner_id: null,
            display_name: null,
            message: "fixture sentence the page does not show",
          },
          // A Group terminal, named by its Group, with no member to open.
          {
            code: "group_terminal_unconfirmed",
            group_id: "g_1",
            actor_id: null,
            owner_id: "o1",
            display_name: "Night shift",
            message: "fixture terminal sentence the page does not show",
          },
          // A member that waits for a manual start, with its member to open.
          {
            code: "member_manual_start_required",
            group_id: "g_1",
            actor_id: "helper",
            owner_id: null,
            display_name: "Helper",
            message: "fixture manual start sentence the page does not show",
          },
        ],
      }),
      in_place: false,
      local_restart: true,
    },
  });
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: false,
    error: { code: "local_not_supported", message: "not yet" },
  });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({}, true));
  await act(async () => root.render(<UpdateTab onOpenMember={openMember} />));
  await click("update.restart");
  expect(button("update.keepAgents")?.disabled).toBe(true);
  expect(text()).toContain("update.keepUnavailable");
  // A code this page does not know shows CCCC's own sentence, which names whom it is about.
  expect(text()).toContain("CCCC cannot confirm Peer's tools.");
  // A known one is worded here, led by the member's name when it names one.
  expect(text()).toContain(
    'update.keepReasonFor {"name":"Build / Lead","reason":"update.keepReason.mcp_not_observed"}',
  );
  expect(text()).toContain("update.keepReason.owner_unreachable");
  // Without a display name, the member is named by its ID.
  expect(text()).toContain(
    'update.keepReasonFor {"name":"reviewer","reason":"update.keepReason.runtime_not_covered"}',
  );
  expect(text()).not.toContain('"reason":"update.keepReason.owner_unreachable"');
  expect(text()).not.toContain("fixture sentence the page does not show");
  expect(text()).toContain(
    'update.keepReasonFor {"name":"Night shift","reason":"update.keepReason.group_terminal_unconfirmed"}',
  );
  expect(text()).not.toContain("fixture terminal sentence the page does not show");
  expect(text()).toContain(
    'update.keepReasonFor {"name":"Helper","reason":"update.keepReason.member_manual_start_required"}',
  );
  expect(text()).not.toContain("fixture manual start sentence the page does not show");
  const memberButtons = [...host.querySelectorAll("button")].filter(
    (element) => element.textContent === "update.viewMember",
  );
  expect(memberButtons).toHaveLength(4);
  await act(async () => memberButtons[1].click());
  expect(openMember).toHaveBeenCalledExactlyOnceWith("g_1", "lead");
  await act(async () => memberButtons[3].click());
  expect(openMember).toHaveBeenCalledTimes(2);
  expect(openMember).toHaveBeenLastCalledWith("g_1", "helper");
  expect(api.startUpdate).not.toHaveBeenCalled();

  await click("update.restartAgents");
  expect(api.startUpdate).toHaveBeenCalledWith(
    { source: "local", version: "0.4.58", token: "fixture-token", source_id: "b".repeat(64) },
    "restart",
  );
  expect(text()).toContain('update.rejectedLocal {"reason":"not yet"}');
});

it("a lost answer to a restart into a rebuilt program waits for that file's result, not another of the same version", async () => {
  vi.useFakeTimers();
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: rebuilt({ allowed: true, refusals: [] }),
      in_place: false,
      local_restart: true,
    },
  });
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: false,
    error: { code: "NETWORK_ERROR", message: "Failed to fetch" },
  });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({}, true));
  await render();
  await click("update.restart");
  await click("update.restartAgents");
  expect(text()).toContain('update.lostLocal {"version":"0.4.58"}');

  // Another restart into a build of the same version is not this one's result.
  const restarted = (over: Record<string, unknown>) =>
    status({
      last: installed({
        transaction: "other",
        to_version: "0.4.58",
        result: "restarted",
        source: "local",
        token: "another-file",
        ...over,
      }),
    });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(restarted({}));
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain("update.lostLocal");
  // Nor is a result that does not name the file it restarted into.
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(restarted({ token: undefined }));
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain("update.lostLocal");

  // Nor one for the same file answering as another build.
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    restarted({ token: "fixture-token", source_id: "c".repeat(64) }),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain("update.lostLocal");

  const member = (actor_id: string, title: string | null) => ({
    group_id: "g_fixture",
    actor_id,
    title,
  });
  // The result comes first; its agents are still being looked for.
  const found = { transaction: "this", token: "fixture-token", source_id: "b".repeat(64) };
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    restarted({
      ...found,
      agents: {
        state: "observing",
        reattached: [],
        restarted: [],
        not_back: [],
        unconfirmed: [member("peer-1", "Reviewer")],
      },
    }),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).not.toContain("update.lostLocal");
  expect(text()).toContain("update.agents.observing");
  expect(text()).not.toContain("update.agents.unconfirmed");

  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    restarted({
      ...found,
      agents: {
        state: "unconfirmed",
        reattached: [member("peer-1", "Reviewer"), member("peer-2", null)],
        restarted: [],
        not_back: [member("peer-3", "Writer")],
        unconfirmed: [member("peer-4", null)],
      },
    }),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).not.toContain("update.lostLocal");
  expect(text()).toContain('update.last.restarted {"from":"0.4.58","to":"0.4.58","reason":"—"}');
  // The agents it kept, and those it could not find or confirm, each by title or ID.
  expect(text()).toContain(
    'update.agents.reattached {"names":"Reviewerupdate.agents.separatorpeer-2"}',
  );
  expect(text()).toContain('update.agents.notBack {"names":"Writer"}');
  expect(text()).toContain('update.agents.unconfirmed {"names":"peer-4"}');
  expect(text()).not.toContain("update.agents.restarted");
});

it("matches the current program's offered transaction if the start reply is lost", async () => {
  vi.useFakeTimers();
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(status({}, true));
  vi.mocked(api.checkForUpdate).mockResolvedValue({
    ok: true,
    result: {
      check: {
        ...newer,
        local: {
          state: "current",
          version: "0.4.58",
          source_id: "a".repeat(64),
          token: "current-run",
          transaction: "local-txn",
          keep: { allowed: true, refusals: [] },
        },
      },
      in_place: true,
      local_restart: true,
    },
  });
  vi.mocked(api.startUpdate).mockResolvedValue({
    ok: false,
    error: { code: "NETWORK_ERROR", message: "Failed to fetch" },
  });
  await render();
  expect(api.checkForUpdate).not.toHaveBeenCalled();
  await click("update.restart");
  expect(text()).toContain('update.confirmCurrent {"version":"0.4.58"}');
  expect(api.startUpdate).not.toHaveBeenCalled();
  await click("update.keepAgents");
  expect(api.checkForUpdate).toHaveBeenCalledExactlyOnceWith("local");
  expect(api.startUpdate).toHaveBeenCalledExactlyOnceWith(
    {
      source: "local",
      version: "0.4.58",
      source_id: "a".repeat(64),
      token: "current-run",
      transaction: "local-txn",
    },
    "keep",
  );
  expect(text()).toContain("update.lostLocal");
  const result = installed({
    result: "restarted",
    source: "local",
    to_version: "0.4.58",
    token: "file-token",
    source_id: "a".repeat(64),
  });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({ last: { ...result, transaction: "different-txn" } }, true),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).toContain("update.lostLocal");
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    status({ last: { ...result, transaction: "local-txn" } }, true),
  );
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  expect(text()).not.toContain("update.lostLocal");
  expect(text()).toContain("update.last.restarted");
});

it("offers no restart on a host that cannot carry it out", async () => {
  await render();
  expect(button("update.restart")).toBeUndefined();
  expect(button("update.check")).toBeDefined();
});

it("words a restart into a rebuilt program as a restart, never as an update to an earlier version", async () => {
  const local = (over: Record<string, unknown>) =>
    status({ last: installed({ to_version: "0.4.58", source: "local", token: "t", ...over }) });
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    local({ result: "not_started", stage: "arm", reason: "changed after it was checked" }),
  );
  await render();
  expect(text()).toContain(
    'update.last.notStartedLocal {"from":"0.4.58","to":"0.4.58","reason":"arm: changed after it was checked"}',
  );
  await act(async () => root.unmount());
  root = createRoot(host);
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(
    local({ result: "abandoned", stage: "recover" }),
  );
  await render();
  // Recovery changed no files and started nothing: no earlier version came back.
  expect(text()).toContain("update.last.abandonedLocal");
  expect(text()).not.toContain("update.last.abandoned ");
  await act(async () => root.unmount());
  root = createRoot(host);
  vi.mocked(api.fetchUpdateStatus).mockResolvedValue(local({ result: "unconfirmed" }));
  await render();
  expect(text()).toContain("update.last.unconfirmedLocal");
});
