// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from "vite-plus/test";

import {
  captureSendComposerState,
  clearSendComposerState,
  restoreFailedSendComposerState,
} from "../hooks/chat/chatComposerState";
import { useGroupStore } from "./useGroupStore";
import {
  composerDraftEntryKey,
  createComposerDraftWriter,
  desiredComposerDraftEntries,
  dropOtherComposerDraftEntries,
  parseComposerDraftEntry,
  takeComposerDraftEntries,
  webIdentityKey,
} from "./composerDraftKeep";
import { useComposerStore, type GroupDraft } from "./useComposerStore";

const KEY = "token:0123456789abcdef";
const initialComposer = useComposerStore.getState();

function draft(overrides: Partial<GroupDraft> = {}): GroupDraft {
  return {
    composerText: "hello team",
    composerFiles: [],
    toText: "",
    replyTarget: null,
    quotedPresentationRef: null,
    quotedVoiceDocumentRef: null,
    messageMode: "send",
    ...overrides,
  };
}

function entry(groupId: string, value: GroupDraft, key = KEY): string | undefined {
  useComposerStore.setState({
    ...initialComposer,
    activeGroupId: "",
    drafts: { [groupId]: value },
  });
  return desiredComposerDraftEntries(useComposerStore.getState(), key).get(groupId);
}

beforeEach(() => {
  sessionStorage.clear();
  useComposerStore.setState(initialComposer, true);
});

describe("webIdentityKey", () => {
  it("names the local browser and each token by its public ID, never by its label", () => {
    expect(
      webIdentityKey({
        login_active: false,
        current_browser_signed_in: true,
        principal_kind: "local",
        user_id: "local",
      }),
    ).toBe("local:local");
    expect(
      webIdentityKey({
        login_active: true,
        current_browser_signed_in: true,
        principal_kind: "token",
        user_id: "local",
        token_id: "aa11",
      }),
    ).toBe("token:aa11");
    expect(
      webIdentityKey({
        login_active: true,
        current_browser_signed_in: true,
        principal_kind: "token",
        user_id: "shared",
        token_id: "bb22",
      }),
    ).not.toBe(
      webIdentityKey({
        login_active: true,
        current_browser_signed_in: true,
        principal_kind: "token",
        user_id: "shared",
        token_id: "cc33",
      }),
    );
  });

  it("has no key for an anonymous browser or a token session without an ID", () => {
    expect(
      webIdentityKey({
        login_active: true,
        current_browser_signed_in: false,
        principal_kind: "anonymous",
        user_id: "",
      }),
    ).toBeNull();
    expect(
      webIdentityKey({
        login_active: true,
        current_browser_signed_in: true,
        principal_kind: "token",
        user_id: "alice",
      }),
    ).toBeNull();
    expect(webIdentityKey(null)).toBeNull();
  });
});

describe("which drafts are kept", () => {
  it("keeps text with its recipients, send mode and mentions, and reads them back unchanged", () => {
    const value = draft({
      composerText: "@codex-1 please check #ops",
      toText: "codex-1",
      messageMode: "request_reply",
      composerAgentMentionTokens: [
        { actorId: "codex-1", token: "@codex-1", start: 0, end: 8, scope: "selected" },
      ],
      composerGroupMentionTokens: [{ groupId: "g-ops", token: "#ops", start: 22, end: 26 }],
    });
    const raw = entry("g-a", value);
    expect(raw).toBeDefined();
    expect(parseComposerDraftEntry(raw ?? null, KEY, "g-a")).toEqual({
      ...value,
      destGroupId: "g-a",
      retryCandidate: null,
    });
  });

  it.each<[string, Partial<GroupDraft>]>([
    ["blank text", { composerText: "   " }],
    ["an attachment", { composerFiles: [new File(["x"], "a.txt")] }],
    ["a reply", { replyTarget: { eventId: "ev1", by: "user", text: "earlier" } }],
    [
      "a failed-send retry",
      {
        retryCandidate: {
          id: "local-1",
          originGroupId: "g-a",
          retryKey: "k",
          text: "hello team",
          files: [],
        },
      },
    ],
    [
      "a quoted presentation",
      {
        quotedPresentationRef: {
          kind: "presentation_ref",
          slot_id: "slot-1",
        } as GroupDraft["quotedPresentationRef"],
      },
    ],
    ["another Group as destination", { destGroupId: "g-b" }],
    [
      "a mention of a Group on another instance",
      {
        composerGroupMentionTokens: [
          { groupId: "g-r", token: "#remote", start: 0, end: 7, remote: {} as never },
        ],
      },
    ],
    ["text past the limit", { composerText: "x".repeat(64 * 1024 + 1) }],
  ])("does not keep a draft with %s", (_label, overrides) => {
    expect(entry("g-a", draft(overrides))).toBeUndefined();
  });

  it("does not keep an untouched task prefix in the active composer", () => {
    useComposerStore.setState({
      activeGroupId: "g-a",
      composerText: "Task T1: ",
      taskPrefillId: "T1",
    });
    expect(desiredComposerDraftEntries(useComposerStore.getState(), KEY).size).toBe(0);
  });

  it.each<[string, (raw: Record<string, unknown>) => unknown]>([
    ["another credential", (raw) => ({ ...raw, key: "token:other" })],
    ["another format version", (raw) => ({ ...raw, v: 2 })],
    ["an unknown send mode", (raw) => ({ ...raw, messageMode: "broadcast" })],
    ["recipients that are not text", (raw) => ({ ...raw, toText: ["codex-1"] })],
    [
      "a mention that no longer matches the text",
      (raw) => ({
        ...raw,
        agentMentions: [
          { actorId: "codex-1", token: "@codex-1", start: 3, end: 11, scope: "selected" },
        ],
      }),
    ],
  ])("drops an entry with %s", (_label, change) => {
    const raw = JSON.parse(entry("g-a", draft()) ?? "{}");
    expect(parseComposerDraftEntry(JSON.stringify(change(raw)), KEY, "g-a")).toBeNull();
    expect(parseComposerDraftEntry("{not json", KEY, "g-a")).toBeNull();
  });
});

describe("tab storage", () => {
  it("returns only this credential's drafts for visible Groups and deletes the rest", () => {
    const mine = entry("g-a", draft()) ?? "";
    const hidden = entry("g-hidden", draft()) ?? "";
    const theirs = entry("g-b", draft(), "token:someone-else") ?? "";
    sessionStorage.setItem(composerDraftEntryKey("g-a"), mine);
    sessionStorage.setItem(composerDraftEntryKey("g-hidden"), hidden);
    sessionStorage.setItem(composerDraftEntryKey("g-b"), theirs);
    sessionStorage.setItem(composerDraftEntryKey("g-bad"), "{");
    sessionStorage.setItem("unrelated", "kept");

    const drafts = takeComposerDraftEntries(sessionStorage, KEY, new Set(["g-a", "g-b", "g-bad"]));

    expect(Object.keys(drafts)).toEqual(["g-a"]);
    expect(sessionStorage.getItem(composerDraftEntryKey("g-a"))).toBe(mine);
    expect(sessionStorage.getItem(composerDraftEntryKey("g-hidden"))).toBeNull();
    expect(sessionStorage.getItem(composerDraftEntryKey("g-b"))).toBeNull();
    expect(sessionStorage.getItem(composerDraftEntryKey("g-bad"))).toBeNull();
    expect(sessionStorage.getItem("unrelated")).toBe("kept");
  });

  it("drops another credential's entries before anything is read", () => {
    sessionStorage.setItem(
      composerDraftEntryKey("g-a"),
      entry("g-a", draft(), "token:previous") ?? "",
    );
    sessionStorage.setItem(composerDraftEntryKey("g-b"), entry("g-b", draft()) ?? "");
    dropOtherComposerDraftEntries(sessionStorage, KEY);
    expect(sessionStorage.getItem(composerDraftEntryKey("g-a"))).toBeNull();
    expect(sessionStorage.getItem(composerDraftEntryKey("g-b"))).not.toBeNull();
  });

  it("follows typing, and removes the entry as soon as a send clears the composer", () => {
    useComposerStore.setState({ activeGroupId: "g-a" });
    const write = createComposerDraftWriter(sessionStorage, KEY);
    const unsubscribe = useComposerStore.subscribe((state) => write(state));

    useComposerStore.getState().setComposerText("first words");
    expect(
      parseComposerDraftEntry(sessionStorage.getItem(composerDraftEntryKey("g-a")), KEY, "g-a")
        ?.composerText,
    ).toBe("first words");

    clearSendComposerState("g-a");
    expect(sessionStorage.getItem(composerDraftEntryKey("g-a"))).toBeNull();
    unsubscribe();
  });

  it("keeps typing working and leaves no older copy when the store refuses a write", () => {
    const items = new Map<string, string>();
    let full = false;
    const storage = {
      get length() {
        return items.size;
      },
      key: (index: number) => [...items.keys()][index] ?? null,
      getItem: (name: string) => items.get(name) ?? null,
      setItem: (name: string, value: string) => {
        if (full) throw new DOMException("full", "QuotaExceededError");
        items.set(name, value);
      },
      removeItem: (name: string) => void items.delete(name),
      clear: () => items.clear(),
    } as Storage;
    useComposerStore.setState({ activeGroupId: "g-a" });
    const write = createComposerDraftWriter(storage, KEY);
    useComposerStore.getState().setComposerText("saved once");
    write(useComposerStore.getState());
    expect(items.has(composerDraftEntryKey("g-a"))).toBe(true);

    full = true;
    useComposerStore.getState().setComposerText("saved once, then more");
    expect(() => write(useComposerStore.getState())).not.toThrow();
    expect(items.has(composerDraftEntryKey("g-a"))).toBe(false);
    expect(useComposerStore.getState().composerText).toBe("saved once, then more");
  });
});

describe("restoring into the composer", () => {
  const restored = draft({
    composerText: "kept across reload",
    toText: "codex-1",
    destGroupId: "g-a",
  });

  it("fills an empty active composer, recipients and mode included", () => {
    useComposerStore.getState().switchGroup(null, "g-a");
    useComposerStore.getState().restoreDrafts({ "g-a": restored });
    const state = useComposerStore.getState();
    expect(state.composerText).toBe("kept across reload");
    expect(state.toText).toBe("codex-1");
  });

  it.each<[string, () => void]>([
    ["typed text", () => useComposerStore.getState().setComposerText("new words")],
    ["chosen recipients", () => useComposerStore.getState().setToText("claude-1")],
    ["a chosen send mode", () => useComposerStore.getState().setMessageMode("mail")],
    [
      "an attachment",
      () => useComposerStore.getState().appendComposerFiles([new File(["x"], "a.txt")]),
    ],
  ])("leaves the active composer alone after the user added %s", (_label, act) => {
    useComposerStore.getState().switchGroup(null, "g-a");
    act();
    const before = useComposerStore.getState();
    useComposerStore.getState().restoreDrafts({ "g-a": restored });
    const after = useComposerStore.getState();
    expect(after.composerText).toBe(before.composerText);
    expect(after.toText).toBe(before.toText);
    expect(after.messageMode).toBe(before.messageMode);
    expect(after.composerFiles).toBe(before.composerFiles);
  });

  it("replaces an untouched task prefix, as any user draft does", () => {
    useComposerStore.getState().switchGroup(null, "g-a");
    useComposerStore.getState().setTaskPrefill("T1", "Re T1: ");
    useComposerStore.getState().restoreDrafts({ "g-a": restored });
    const state = useComposerStore.getState();
    expect(state.composerText).toBe("kept across reload");
    expect(state.taskPrefillId).toBe("");
  });

  it("adds other Groups' drafts only where memory has none", () => {
    useComposerStore.setState({
      activeGroupId: "g-a",
      drafts: { "g-b": draft({ composerText: "dictated" }) },
    });
    useComposerStore
      .getState()
      .restoreDrafts({
        "g-b": draft({ composerText: "stale" }),
        "g-c": draft({ composerText: "kept" }),
      });
    const { drafts } = useComposerStore.getState();
    expect(drafts["g-b"]?.composerText).toBe("dictated");
    expect(drafts["g-c"]?.composerText).toBe("kept");
  });

  it("drops the previous person's unsent work when another credential takes the page", () => {
    useComposerStore.setState({
      activeGroupId: "g-a",
      composerText: "previous person",
      toText: "codex-1",
      drafts: { "g-b": draft() },
      normalToTextByGroup: { "g-a": "codex-1" },
      failedSendsByGroup: {
        "g-a": [
          { ...draft(), id: "local-1", originGroupId: "g-a", destGroupId: "g-a", retryKey: null },
        ],
      },
    });
    useComposerStore.getState().forgetPersonDrafts();
    const state = useComposerStore.getState();
    expect(state.composerText).toBe("");
    expect(state.toText).toBe("");
    expect(state.drafts).toEqual({});
    expect(state.normalToTextByGroup).toEqual({});
    expect(state.failedSendsByGroup).toEqual({});
    expect(state.activeGroupId).toBe("g-a");
  });
});

describe("a send that fails after another credential took the page", () => {
  function failedSendFrom(groupId: string, text: string) {
    useComposerStore.getState().switchGroup(null, groupId);
    useComposerStore.getState().setComposerText(text);
    const snapshot = captureSendComposerState(groupId, "local-1", null);
    const afterClear = clearSendComposerState(groupId);
    return { snapshot, afterClear };
  }

  beforeEach(() => {
    useGroupStore.setState({ selectedGroupId: "g-a" });
  });

  it("comes back to the same person as before", () => {
    const { snapshot, afterClear } = failedSendFrom("g-a", "will fail");
    restoreFailedSendComposerState(snapshot, afterClear);
    expect(useComposerStore.getState().composerText).toBe("will fail");
  });

  it("is dropped once another credential has taken the page", () => {
    const { snapshot, afterClear } = failedSendFrom("g-a", "previous person's message");
    useComposerStore.getState().forgetPersonDrafts();
    restoreFailedSendComposerState(snapshot, afterClear);
    const state = useComposerStore.getState();
    expect(state.composerText).toBe("");
    expect(state.failedSendsByGroup).toEqual({});
  });
});
