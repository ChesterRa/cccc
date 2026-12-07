// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

const groupsApi = vi.hoisted(() => ({ fetchGroups: vi.fn() }));
vi.mock("../services/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../services/api")>()),
  fetchGroups: groupsApi.fetchGroups,
}));

import { clearSendComposerState } from "./chat/chatComposerState";
import { composerDraftEntryKey } from "../stores/composerDraftKeep";
import { useComposerStore } from "../stores/useComposerStore";
import { useUIStore } from "../stores/useUIStore";
import {
  adoptPageCredential,
  resetComposerDraftKeepForTests,
  useComposerDraftKeep,
} from "./useComposerDraftKeep";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const X = "token:1111111111111111";
const Y = "token:2222222222222222";
const initialComposer = useComposerStore.getState();
let host: HTMLDivElement;
let root: Root | null = null;

function stored(groupId: string, key: string, text: string, toText = "") {
  sessionStorage.setItem(
    composerDraftEntryKey(groupId),
    JSON.stringify({
      v: 1,
      key,
      text,
      toText,
      messageMode: "send",
      agentMentions: [],
      groupMentions: [],
    }),
  );
}

function storedText(groupId: string): string | null {
  const raw = sessionStorage.getItem(composerDraftEntryKey(groupId));
  return raw ? (JSON.parse(raw) as { text: string }).text : null;
}

function groupsResponse(...groupIds: string[]) {
  return { ok: true, result: { groups: groupIds.map((group_id) => ({ group_id })) } };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function Probe({ enabled }: { enabled: boolean }) {
  useComposerDraftKeep(enabled);
  return null;
}

async function render(enabled = true) {
  root ??= createRoot(host);
  await act(async () => root?.render(<Probe enabled={enabled} />));
}

async function unmount() {
  await act(async () => root?.unmount());
  root = null;
}

async function settle() {
  await act(async () => {
    await Promise.resolve();
  });
}

beforeEach(() => {
  sessionStorage.clear();
  resetComposerDraftKeepForTests();
  useComposerStore.setState(initialComposer, true);
  // The app chooses the remembered Group at load, before anything is known about the session.
  useComposerStore.getState().switchGroup(null, "g-a");
  useUIStore.setState({ webIdentityKey: null });
  groupsApi.fetchGroups.mockReset();
  host = document.createElement("div");
  document.body.append(host);
});

afterEach(async () => {
  await unmount();
  host.remove();
});

describe("useComposerDraftKeep", () => {
  it("reads kept drafts back only after the credential and its Group list are known", async () => {
    stored("g-a", X, "typed before the reload", "codex-1");
    const groups = deferred<ReturnType<typeof groupsResponse>>();
    groupsApi.fetchGroups.mockReturnValue(groups.promise);

    await render();
    expect(groupsApi.fetchGroups).not.toHaveBeenCalled();
    useUIStore.setState({ webIdentityKey: X });
    await settle();
    // The empty composer from page load must not delete the entry while the list is read.
    expect(storedText("g-a")).toBe("typed before the reload");
    expect(useComposerStore.getState().composerText).toBe("");

    groups.resolve(groupsResponse("g-a"));
    await settle();
    expect(useComposerStore.getState().composerText).toBe("typed before the reload");
    expect(useComposerStore.getState().toText).toBe("codex-1");

    act(() => useComposerStore.getState().setComposerText("typed before the reload, edited"));
    expect(storedText("g-a")).toBe("typed before the reload, edited");
    act(() => useComposerStore.getState().setComposerText(""));
    expect(storedText("g-a")).toBeNull();
  });

  it("does nothing on a read-only Web or in a Connect frame", async () => {
    stored("g-a", X, "kept");
    useUIStore.setState({ webIdentityKey: X });
    await render(false);
    await settle();
    expect(groupsApi.fetchGroups).not.toHaveBeenCalled();
    expect(useComposerStore.getState().composerText).toBe("");
    expect(storedText("g-a")).toBe("kept");
  });

  it("restores nothing for a Group the credential can no longer see", async () => {
    stored("g-a", X, "visible");
    stored("g-gone", X, "hidden now");
    groupsApi.fetchGroups.mockResolvedValue(groupsResponse("g-a"));
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    expect(useComposerStore.getState().drafts["g-gone"]).toBeUndefined();
    expect(storedText("g-gone")).toBeNull();
  });

  it("never shows one credential's draft to another token with the same label", async () => {
    // Token X typed, then token Y (same user_id label) signed in from another tab; this tab reloads.
    stored("g-a", X, "X's private draft");
    groupsApi.fetchGroups.mockResolvedValue(groupsResponse("g-a"));
    useUIStore.setState({ webIdentityKey: Y });
    await render();
    await settle();
    expect(useComposerStore.getState().composerText).toBe("");
    expect(storedText("g-a")).toBeNull();
  });

  it("clears restored text when another credential takes over without a reload", async () => {
    stored("g-a", X, "X's draft");
    stored("g-b", X, "X's other draft");
    groupsApi.fetchGroups.mockResolvedValue(groupsResponse("g-a", "g-b"));
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    expect(useComposerStore.getState().composerText).toBe("X's draft");

    // Y's Group list is read again instead of reusing the one-second shared read of X's list.
    groupsApi.fetchGroups.mockResolvedValue(groupsResponse("g-a"));
    useUIStore.setState({ webIdentityKey: Y });
    await settle();
    await settle();
    const state = useComposerStore.getState();
    expect(state.composerText).toBe("");
    expect(state.drafts).toEqual({});
    expect(storedText("g-a")).toBeNull();
    expect(storedText("g-b")).toBeNull();
    expect(groupsApi.fetchGroups).toHaveBeenCalledTimes(2);
  });

  it("keeps the same credential's text when it signs in again on the same page", async () => {
    stored("g-a", X, "mine");
    groupsApi.fetchGroups.mockResolvedValue(groupsResponse("g-a"));
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();

    // A mid-session sign-in prompt unmounts the app; the same token signs back in.
    await unmount();
    useUIStore.setState({ webIdentityKey: null });
    act(() => useComposerStore.getState().setComposerText("mine, still typing"));
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    expect(useComposerStore.getState().composerText).toBe("mine, still typing");
    expect(storedText("g-a")).toBe("mine, still typing");
    expect(groupsApi.fetchGroups).toHaveBeenCalledTimes(1);
  });

  it("brings a kept draft back over an untouched task prefix; typing or a send still wins", async () => {
    stored("g-a", X, "kept draft");
    groupsApi.fetchGroups.mockResolvedValue(groupsResponse("g-a"));
    act(() => useComposerStore.getState().setTaskPrefill("T1", "Re T1: "));
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    expect(useComposerStore.getState().composerText).toBe("kept draft");
    expect(useComposerStore.getState().taskPrefillId).toBe("");
    // The first write after the read-back keeps it.
    expect(storedText("g-a")).toBe("kept draft");

    act(() => useComposerStore.getState().setComposerText("kept draft, then more"));
    expect(storedText("g-a")).toBe("kept draft, then more");
    act(() => {
      clearSendComposerState("g-a");
    });
    expect(storedText("g-a")).toBeNull();
  });

  it.each<
    [string, () => void, (state: ReturnType<typeof useComposerStore.getState>) => unknown, unknown]
  >([
    [
      "recipients",
      () => useComposerStore.getState().setToText("claude-1"),
      (s) => s.toText,
      "claude-1",
    ],
    [
      "a send mode",
      () => useComposerStore.getState().setMessageMode("mail"),
      (s) => s.messageMode,
      "mail",
    ],
  ])(
    "does not undo %s chosen while the kept draft was being read",
    async (_label, choose, read, chosen) => {
      stored("g-a", X, "kept draft", "codex-1");
      const groups = deferred<ReturnType<typeof groupsResponse>>();
      groupsApi.fetchGroups.mockReturnValue(groups.promise);
      useUIStore.setState({ webIdentityKey: X });
      await render();
      await settle();
      act(() => choose());
      groups.resolve(groupsResponse("g-a"));
      await settle();
      expect(read(useComposerStore.getState())).toBe(chosen);
      expect(useComposerStore.getState().composerText).toBe("");
    },
  );

  it.each<[string, () => void]>([
    [
      "sent a new message",
      () => {
        useComposerStore.getState().setComposerText("sent while the list was read");
        clearSendComposerState("g-a");
      },
    ],
    [
      "emptied the composer",
      () => {
        useComposerStore.getState().setComposerText("x");
        useComposerStore.getState().setComposerText("");
      },
    ],
  ])("does not bring an old draft back after the user %s meanwhile", async (_label, userAct) => {
    stored("g-a", X, "draft from before the reload");
    const groups = deferred<ReturnType<typeof groupsResponse>>();
    groupsApi.fetchGroups.mockReturnValue(groups.promise);
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    act(() => userAct());
    // Gone before the list arrives: a reload now, or a read-back that fails, keeps it gone.
    expect(storedText("g-a")).toBeNull();
    groups.resolve(groupsResponse("g-a"));
    await settle();
    expect(useComposerStore.getState().composerText).toBe("");
    expect(storedText("g-a")).toBeNull();
  });

  it("stops writing under the previous credential as soon as another one is adopted", async () => {
    groupsApi.fetchGroups.mockResolvedValue(groupsResponse("g-a"));
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    act(() => useComposerStore.getState().setComposerText("X typing"));
    expect(storedText("g-a")).toBe("X typing");

    // The sign-in gate adopts Y before React has re-rendered with Y's key.
    act(() => adoptPageCredential(Y));
    expect(useComposerStore.getState().composerText).toBe("");
    expect(storedText("g-a")).toBeNull();
    act(() => useComposerStore.getState().setComposerText("Y typing"));
    expect(storedText("g-a")).toBeNull();
  });

  it("drops the old entry of a Group the user wrote in before the page mode was confirmed", async () => {
    stored("g-a", X, "old draft");
    const groups = deferred<ReturnType<typeof groupsResponse>>();
    groupsApi.fetchGroups.mockReturnValue(groups.promise);
    useUIStore.setState({ webIdentityKey: X });
    await render(false);
    act(() => {
      useComposerStore.getState().setComposerText("sent before the mode was known");
      clearSendComposerState("g-a");
    });
    await render(true);
    expect(storedText("g-a")).toBeNull();
    groups.resolve(groupsResponse("g-a"));
    await settle();
    expect(useComposerStore.getState().composerText).toBe("");
  });

  it("keeps the entry for a later load when the Group list cannot be read", async () => {
    stored("g-a", X, "kept");
    groupsApi.fetchGroups.mockResolvedValue({
      ok: false,
      error: { code: "network", message: "offline" },
    });
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    expect(useComposerStore.getState().composerText).toBe("");
    expect(storedText("g-a")).toBe("kept");
    await act(async () => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(groupsApi.fetchGroups).toHaveBeenCalledTimes(1);
  });

  it("still drops a Group's old entry once the user writes there, even if the list never arrives", async () => {
    stored("g-a", X, "old draft");
    groupsApi.fetchGroups.mockResolvedValue({
      ok: false,
      error: { code: "network", message: "offline" },
    });
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    act(() => useComposerStore.getState().setComposerText("typed meanwhile"));
    expect(storedText("g-a")).toBeNull();
  });

  it("ignores a Group list that arrives after the credential changed", async () => {
    stored("g-a", X, "X's draft");
    const late = deferred<ReturnType<typeof groupsResponse>>();
    groupsApi.fetchGroups
      .mockReturnValueOnce(late.promise)
      .mockResolvedValue(groupsResponse("g-a"));
    useUIStore.setState({ webIdentityKey: X });
    await render();
    await settle();
    useUIStore.setState({ webIdentityKey: Y });
    await settle();
    late.resolve(groupsResponse("g-a"));
    await settle();
    expect(useComposerStore.getState().composerText).toBe("");
  });
});
