// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { useComposerStore } from "../../stores/useComposerStore";
import { usePendingPageWork } from "../../stores/usePendingPageWork";
import { useWorkspaceNavigation } from "../../stores/workspaceNavigation";
import {
  reloadForFailedPart,
  reloadForNewBuild,
  reloadPage,
  reloadPageOnRequest,
} from "./reloadPage";

const mocks = vi.hoisted(() => ({
  answers: vi.fn<() => Promise<boolean>>(),
  refetch: vi.fn(() => Promise.resolve()),
}));
vi.mock("../../services/api/system", () => ({ ccccAnswers: mocks.answers }));
vi.mock("../../utils/vitePreloadRecovery", async (original) => ({
  ...(await original<typeof import("../../utils/vitePreloadRecovery")>()),
  refetchFailedPreloads: mocks.refetch,
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  useComposerStore.setState(useComposerStore.getInitialState(), true);
  usePendingPageWork.setState({
    owners: new Set(),
    hasUnsentReply: undefined,
    settingsMayBeUnsaved: undefined,
  });
  useWorkspaceNavigation.setState({ owners: new Set(), pending: null });
  window.history.replaceState(null, "", "/");
});

it("reports the current unsent draft before asking the trusted entry to reopen", () => {
  const parent = { postMessage: vi.fn() } as unknown as Window;
  vi.spyOn(window, "parent", "get").mockReturnValue(parent);
  const proof = btoa(
    JSON.stringify({
      frame_id: "frame",
      target_instance_id: "target",
      target_device_id: "device",
      parent_origin: "https://entry.test",
      expires_at: "2099-01-01T00:00:00Z",
      signature: "fixture",
    }),
  );
  window.history.replaceState(null, "", `/ui/connect?proof=${encodeURIComponent(proof)}`);
  useComposerStore.setState({ composerText: "unsent" });
  reloadPage();
  expect(parent.postMessage).toHaveBeenNthCalledWith(
    1,
    expect.objectContaining({ type: "workspace_dirty", dirty: true, frame_id: "frame" }),
    "https://entry.test",
  );
  expect(parent.postMessage).toHaveBeenNthCalledWith(
    2,
    expect.objectContaining({ type: "reload", frame_id: "frame" }),
    "https://entry.test",
  );
  vi.mocked(parent.postMessage).mockClear();
  useComposerStore.setState({ activeGroupId: "a" });
  useComposerStore.getState().switchGroup("a", "b");
  reloadPage();
  expect(parent.postMessage).toHaveBeenNthCalledWith(
    1,
    expect.objectContaining({ type: "workspace_dirty", dirty: true }),
    "https://entry.test",
  );
  vi.mocked(parent.postMessage).mockClear();
  useComposerStore.getState().switchGroup("b", "a");
  useComposerStore.getState().setComposerText("");
  // The saved copy for the active Group can be older than the cleared editor.
  reloadPage();
  expect(parent.postMessage).toHaveBeenNthCalledWith(
    1,
    expect.objectContaining({ type: "workspace_dirty", dirty: false }),
    "https://entry.test",
  );
});

it("reloads for a newer build only while the page holds no unsaved work, once per cooldown", () => {
  const parent = { postMessage: vi.fn() } as unknown as Window;
  vi.spyOn(window, "parent", "get").mockReturnValue(parent);
  const proof = btoa(
    JSON.stringify({
      frame_id: "frame",
      target_instance_id: "target",
      target_device_id: "device",
      parent_origin: "https://entry.test",
      expires_at: "2099-01-01T00:00:00Z",
      signature: "fixture",
    }),
  );
  window.history.replaceState(null, "", `/ui/connect?proof=${encodeURIComponent(proof)}`);
  const values = new Map<string, string>();
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
  } as Storage;
  const reloads = () =>
    vi.mocked(parent.postMessage).mock.calls.filter(([message]) => message.type === "reload")
      .length;

  // An unsent draft, unsaved workspace edits or other page work hold the reload back.
  useComposerStore.setState({ composerText: "unsent" });
  expect(reloadForNewBuild(storage, 1_000)).toBe(false);
  useComposerStore.setState({ composerText: "" });
  useWorkspaceNavigation.setState({ owners: new Set([Symbol("draft")]) });
  reloadForNewBuild(storage, 2_000);
  useWorkspaceNavigation.setState({ owners: new Set() });
  usePendingPageWork.setState({ owners: new Set([Symbol("recording")]) });
  reloadForNewBuild(storage, 3_000);
  expect(reloads()).toBe(0);

  // A held-back reload claims no cooldown, so the first reload once the work is gone happens.
  let draft = true;
  usePendingPageWork.setState({ owners: new Set(), hasUnsentReply: () => draft });
  expect(reloadForNewBuild(storage, 3_500)).toBe(false);
  expect(values.size).toBe(0);
  draft = false;
  // A field may be left in a section of Settings that is not in view.
  let edited = true;
  usePendingPageWork.setState({ settingsMayBeUnsaved: () => edited });
  expect(reloadForNewBuild(storage, 3_600)).toBe(false);
  edited = false;
  expect(reloadForNewBuild(storage, 4_000)).toBe(true);
  expect(reloads()).toBe(1);
  expect(reloadForNewBuild(storage, 5_000)).toBe(false);
  expect(reloads()).toBe(1);
});

it("asks CCCC before it reloads for a part that did not load, and then looks at the page again", async () => {
  const reload = vi.spyOn(window.location, "reload").mockImplementation(() => {});
  sessionStorage.clear();
  // Cut off: a reload would show the browser's error page instead of this one.
  mocks.answers.mockResolvedValueOnce(false);
  expect(await reloadForFailedPart()).toBe("unreachable");
  expect(reload).not.toHaveBeenCalled();

  // Typed while the answer was on its way.
  mocks.answers.mockImplementationOnce(async () => {
    useComposerStore.setState({ composerText: "typed meanwhile" });
    return true;
  });
  expect(await reloadForFailedPart()).toBe("held");
  expect(reload).not.toHaveBeenCalled();

  useComposerStore.setState({ composerText: "" });
  mocks.answers.mockClear();
  mocks.answers.mockResolvedValue(true);
  // The files that failed are fetched before the reload, which can take a moment as well.
  mocks.refetch.mockImplementationOnce(async () => {
    useComposerStore.setState({ composerText: "typed even later" });
  });
  expect(await reloadForFailedPart()).toBe("held");
  expect(await reloadForFailedPart()).toBe("held");
  expect(mocks.refetch).toHaveBeenCalledTimes(1);
  expect(reload).not.toHaveBeenCalled();
  useComposerStore.setState({ composerText: "" });
  mocks.answers.mockClear();
  // The part and the page both ask about one failure.
  expect(await Promise.all([reloadForFailedPart(), reloadForFailedPart()])).toEqual([
    "reloading",
    "reloading",
  ]);
  expect(mocks.answers).toHaveBeenCalledTimes(1);
  expect(reload).toHaveBeenCalledTimes(1);
});

it("fetches the failed files before a refresh asked for by hand, then asks about what is there", async () => {
  const reload = vi.spyOn(window.location, "reload").mockImplementation(() => {});
  const confirm = vi.fn().mockReturnValue(false);
  vi.stubGlobal("confirm", confirm);
  mocks.refetch.mockImplementationOnce(async () => {
    expect(confirm).not.toHaveBeenCalled();
    useComposerStore.setState({ composerText: "typed meanwhile" });
  });
  await reloadPageOnRequest("Continue?");
  expect(confirm).toHaveBeenCalledExactlyOnceWith("Continue?");
  expect(reload).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  await reloadPageOnRequest("Continue?");
  expect(reload).toHaveBeenCalledTimes(1);
});

it("does not replace the conversation when the session storage getter itself throws", () => {
  vi.spyOn(window, "sessionStorage", "get").mockImplementation(() => {
    throw new Error("storage is not available");
  });
  expect(reloadForNewBuild()).toBe(false);
});
