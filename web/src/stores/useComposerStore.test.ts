import { describe, expect, it } from "vite-plus/test";

import { getComposerDestGroupDisplayValue, useComposerStore } from "./useComposerStore";

describe("useComposerStore helpers", () => {
  it("shows the selected group while composer state is still switching groups", () => {
    expect(getComposerDestGroupDisplayValue("old-group", "new-group", false)).toBe("new-group");
  });
});

describe("useComposerStore clearComposer", () => {
  it("returns cross-group routing to the active group", () => {
    useComposerStore.setState({
      activeGroupId: "current-group",
      composerText: "hello",
      destGroupId: "target-group",
    });

    useComposerStore.getState().clearComposer();

    expect(useComposerStore.getState().destGroupId).toBe("current-group");
  });

  it("clears a quoted voice document after a successful send reset", () => {
    useComposerStore.setState({
      activeGroupId: "current-group",
      quotedVoiceDocumentRef: {
        kind: "voice_document_ref",
        group_id: "current-group",
        document_path: "voice/notes.md",
        title: "Notes",
      },
    });

    useComposerStore.getState().clearComposer();

    expect(useComposerStore.getState().quotedVoiceDocumentRef).toBeNull();
  });
});

describe("useComposerStore group drafts", () => {
  it("keeps a Group's draft while no Group is selected", () => {
    // The chat shows no composer while no Group is selected; the draft lives here.
    useComposerStore.setState({
      activeGroupId: "group-a",
      composerText: "half a thought",
      drafts: {},
    });

    useComposerStore.getState().switchGroup("group-a", "");
    expect(useComposerStore.getState().composerText).toBe("");

    useComposerStore.getState().switchGroup("", "group-a");
    expect(useComposerStore.getState().composerText).toBe("half a thought");
  });
});

describe("useComposerStore voice document drafts", () => {
  it("keeps quoted documents scoped to their original group", () => {
    useComposerStore.setState({
      activeGroupId: "group-a",
      composerText: "Review this",
      quotedVoiceDocumentRef: {
        kind: "voice_document_ref",
        group_id: "group-a",
        document_path: "voice/a.md",
        title: "A",
      },
      drafts: {},
    });

    useComposerStore.getState().switchGroup("group-a", "group-b");
    expect(useComposerStore.getState().quotedVoiceDocumentRef).toBeNull();

    useComposerStore.getState().switchGroup("group-b", "group-a");
    expect(useComposerStore.getState().quotedVoiceDocumentRef?.document_path).toBe("voice/a.md");
  });

  it("clears an archived document from the active composer and its saved draft", () => {
    const ref = {
      kind: "voice_document_ref" as const,
      group_id: "group-a",
      document_id: "doc-a",
      document_path: "voice/a.md",
      title: "A",
    };
    useComposerStore.setState({
      activeGroupId: "group-a",
      quotedVoiceDocumentRef: ref,
      drafts: {
        "group-a": {
          composerText: "Review this",
          composerFiles: [],
          toText: "",
          replyTarget: null,
          quotedPresentationRef: null,
          quotedVoiceDocumentRef: ref,
          messageMode: "send",
        },
      },
    });

    useComposerStore
      .getState()
      .clearQuotedVoiceDocumentRefsForDocument("group-a", {
        document_id: "doc-a",
        document_path: "archive/a.md",
        title: "A",
        status: "archived",
      });

    expect(useComposerStore.getState().quotedVoiceDocumentRef).toBeNull();
    expect(useComposerStore.getState().drafts["group-a"]?.quotedVoiceDocumentRef).toBeNull();
  });

  it("clears an archived document from an inactive group draft", () => {
    const ref = {
      kind: "voice_document_ref" as const,
      group_id: "group-a",
      document_path: "voice/a.md",
    };
    useComposerStore.setState({
      activeGroupId: "group-b",
      quotedVoiceDocumentRef: null,
      drafts: {
        "group-a": {
          composerText: "Review this",
          composerFiles: [],
          toText: "",
          replyTarget: null,
          quotedPresentationRef: null,
          quotedVoiceDocumentRef: ref,
          messageMode: "send",
        },
      },
    });

    useComposerStore
      .getState()
      .clearQuotedVoiceDocumentRefsForDocument("group-a", {
        document_id: "",
        document_path: "voice/a.md",
        title: "A",
        status: "archived",
      });

    expect(useComposerStore.getState().drafts["group-a"]?.quotedVoiceDocumentRef).toBeNull();
  });
});

describe("useComposerStore failed-send restore", () => {
  const snapshot = {
    id: "local-1",
    originGroupId: "group-a",
    destGroupId: "group-a",
    retryKey: "key",
    composerText: "lost words",
    composerFiles: [],
    toText: "",
    replyTarget: null,
    quotedPresentationRef: null,
    quotedVoiceDocumentRef: null,
    messageMode: "send" as const,
  };
  const seed = (composerText: string, taskPrefillId: string) =>
    useComposerStore.setState({
      ...useComposerStore.getInitialState(),
      activeGroupId: "group-a",
      composerText,
      taskPrefillId,
      failedSendsByGroup: { "group-a": [snapshot] },
    });

  it("replaces an untouched task prefix", () => {
    seed("[T7] ", "T7");
    expect(useComposerStore.getState().restoreFailedSend("group-a", "local-1")).toBe(true);
    expect(useComposerStore.getState().composerText).toBe("lost words");
  });

  it("keeps an edited prefix", () => {
    seed("[T7] my reply", "");
    expect(useComposerStore.getState().restoreFailedSend("group-a", "local-1")).toBe(false);
    expect(useComposerStore.getState().composerText).toBe("[T7] my reply");
  });
});
