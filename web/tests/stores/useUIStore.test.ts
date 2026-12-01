import { beforeEach, describe, expect, it, vi } from "vite-plus/test";

function makeStorage() {
  const data = new Map<string, string>();
  return {
    getItem: vi.fn((key: string) => data.get(key) ?? null),
    setItem: vi.fn((key: string, value: string) => {
      data.set(key, String(value));
    }),
    removeItem: vi.fn((key: string) => {
      data.delete(key);
    }),
    clear: vi.fn(() => {
      data.clear();
    }),
  };
}

const localStorageMock = makeStorage();
vi.stubGlobal("localStorage", localStorageMock);
vi.stubGlobal("window", { setTimeout, clearTimeout });

describe("useUIStore sidebar width", () => {
  beforeEach(() => {
    vi.resetModules();
    localStorageMock.clear();
  });

  it("clamps persisted sidebar width through the public setter", async () => {
    const mod = await import("../../src/stores/useUIStore");
    mod.useUIStore.setState({ sidebarWidth: mod.SIDEBAR_DEFAULT_WIDTH });

    mod.useUIStore.getState().setSidebarWidth(999);
    expect(mod.useUIStore.getState().sidebarWidth).toBe(mod.SIDEBAR_MAX_WIDTH);

    mod.useUIStore.getState().setSidebarWidth(120);
    expect(mod.useUIStore.getState().sidebarWidth).toBe(mod.SIDEBAR_MIN_WIDTH);
  });

  it("exports a stable clamp helper for desktop resize math", async () => {
    const mod = await import("../../src/stores/useUIStore");
    expect(mod.clampSidebarWidth(NaN)).toBe(mod.SIDEBAR_DEFAULT_WIDTH);
    expect(mod.clampSidebarWidth(281.7)).toBe(282);
    expect(mod.SIDEBAR_MAX_WIDTH).toBe(360);
    expect(mod.getSidebarWidthCssValue(999)).toBe("clamp(200px, 360px, min(360px, 34vw))");
  });

  it("tracks presentation dock open state per group", async () => {
    const mod = await import("../../src/stores/useUIStore");
    mod.useUIStore.getState().setChatPresentationDockOpen("g-demo", true);
    expect(
      mod.getChatSession("g-demo", mod.useUIStore.getState().chatSessions).presentationDockOpen,
    ).toBe(true);

    mod.useUIStore.getState().setChatPresentationDockOpen("g-demo", false);
    expect(
      mod.getChatSession("g-demo", mod.useUIStore.getState().chatSessions).presentationDockOpen,
    ).toBe(false);
  });

  it("does not publish duplicate chat scroll state updates", async () => {
    const mod = await import("../../src/stores/useUIStore");
    const listener = vi.fn();
    const unsubscribe = mod.useUIStore.subscribe(listener);

    mod.useUIStore.getState().setShowScrollButton("g-demo", true);
    mod.useUIStore.getState().setShowScrollButton("g-demo", true);
    mod.useUIStore.getState().setChatUnreadCount("g-demo", 3);
    mod.useUIStore.getState().setChatUnreadCount("g-demo", 3);

    expect(listener).toHaveBeenCalledTimes(2);
    unsubscribe();
  });

  it("does not publish the same chat scroll snapshot twice", async () => {
    const mod = await import("../../src/stores/useUIStore");
    const listener = vi.fn();
    const unsubscribe = mod.useUIStore.subscribe(listener);
    const snapshot = {
      mode: "detached" as const,
      anchorId: "event-42",
      offsetPx: 80,
      updatedAt: 123,
    };

    mod.useUIStore.getState().setChatScrollSnapshot("g-demo", snapshot);
    mod.useUIStore.getState().setChatScrollSnapshot("g-demo", snapshot);

    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();
  });

  it("keeps detached scroll snapshots only for the current page lifetime", async () => {
    let mod = await import("../../src/stores/useUIStore");
    mod.useUIStore
      .getState()
      .setChatScrollSnapshot("g-demo", {
        mode: "detached",
        anchorId: "evt-42",
        offsetPx: 96,
        updatedAt: 123456,
      });

    expect(
      mod.getChatSession("g-demo", mod.useUIStore.getState().chatSessions).scrollSnapshot,
    ).toEqual({ mode: "detached", anchorId: "evt-42", offsetPx: 96, updatedAt: 123456 });

    vi.resetModules();
    mod = await import("../../src/stores/useUIStore");
    expect(
      mod.getChatSession("g-demo", mod.useUIStore.getState().chatSessions).scrollSnapshot,
    ).toBeNull();
  });

  it("ignores legacy persisted scroll snapshots on reload", async () => {
    localStorageMock.setItem(
      "cccc-chat-sessions",
      JSON.stringify({
        "g-demo": {
          chatFilter: "all",
          scrollSnapshot: { mode: "follow", anchorId: "evt-stale", offsetPx: 40, updatedAt: 200 },
        },
      }),
    );

    const mod = await import("../../src/stores/useUIStore");
    expect(
      mod.getChatSession("g-demo", mod.useUIStore.getState().chatSessions).scrollSnapshot,
    ).toBeNull();
  });

  it("keeps a Group on Attachments across a reload and drops an unknown filter", async () => {
    localStorageMock.setItem(
      "cccc-chat-sessions",
      JSON.stringify({
        "g-files": { chatFilter: "attachments" },
        "g-odd": { chatFilter: "images" },
      }),
    );

    const mod = await import("../../src/stores/useUIStore");
    const sessions = mod.useUIStore.getState().chatSessions;
    expect(mod.getChatSession("g-files", sessions).chatFilter).toBe("attachments");
    expect(mod.getChatSession("g-odd", sessions).chatFilter).toBe("all");
  });

  it("ignores obsolete runtime dock and Presentation display payloads on reload", async () => {
    localStorageMock.setItem(
      "cccc-chat-sessions",
      JSON.stringify({
        "g-demo": {
          runtimeDockExpanded: 1,
          runtimeDockFocusedActorId: { actor: "coder" },
          presentationDisplayMode: "modal",
        },
      }),
    );

    const mod = await import("../../src/stores/useUIStore");
    const session = mod.getChatSession("g-demo", mod.useUIStore.getState().chatSessions);
    expect(session).toMatchObject({ presentationDockOpen: false, presentationCompact: true });
    expect(session).not.toHaveProperty("presentationDisplayMode");
    expect(session).not.toHaveProperty("runtimeDockExpanded");
  });
});

describe("Group work view preferences", () => {
  beforeEach(() => {
    vi.resetModules();
    localStorageMock.clear();
  });
  it("restores independent views and pages after a browser reload", async () => {
    let mod = await import("../../src/stores/useUIStore");
    mod.useUIStore.getState().setGroupWorkView("g1", "terminals");
    mod.useUIStore.getState().setGroupTerminalPage("g1", 2);
    mod.useUIStore.getState().setGroupWorkView("g2", "messages");
    mod.useUIStore.getState().setGroupTerminalPage("g2", 1);
    vi.resetModules();
    mod = await import("../../src/stores/useUIStore");
    expect(mod.getChatSession("g1", mod.useUIStore.getState().chatSessions)).toMatchObject({
      workView: "terminals",
      terminalPage: 2,
    });
    expect(mod.getChatSession("g2", mod.useUIStore.getState().chatSessions)).toMatchObject({
      workView: "messages",
      terminalPage: 1,
    });
    expect(mod.groupMessagesVisible("g1", mod.useUIStore.getState())).toBe(false);
    expect(mod.groupMessagesVisible("g2", mod.useUIStore.getState())).toBe(true);
  });
  it("ignores malformed preferences and never treats hidden messages as visible", async () => {
    localStorageMock.setItem(
      "cccc-chat-sessions",
      JSON.stringify({
        g1: { workView: {}, terminalPage: -8 },
        g2: { workView: "terminals", terminalPage: 1.5 },
      }),
    );
    const mod = await import("../../src/stores/useUIStore");
    expect(mod.getChatSession("g1", mod.useUIStore.getState().chatSessions)).toMatchObject({
      workView: "messages",
      terminalPage: 0,
    });
    expect(mod.getChatSession("g2", mod.useUIStore.getState().chatSessions).terminalPage).toBe(0);
    mod.useUIStore.getState().setSmallScreen(true);
    mod.useUIStore.getState().setChatMobileSurface("g1", "presentation");
    expect(mod.groupMessagesVisible("g1", mod.useUIStore.getState())).toBe(false);
    mod.useUIStore.getState().setSmallScreen(false);
    mod.useUIStore.getState().setActiveTab("actor-1");
    expect(mod.groupMessagesVisible("g1", mod.useUIStore.getState())).toBe(false);
  });
});

describe("workspace editor visibility", () => {
  it("keeps a file tree compatible with visible chat, but excludes the covering file viewer", async () => {
    const mod = await import("../../src/stores/useUIStore");
    const store = mod.useUIStore;
    store.getState().setActiveTab("chat");
    store.getState().setSmallScreen(false);
    store.getState().setGroupWorkView("files-group", "messages");
    store.getState().setChatFilesPanelOpen("files-group", true);
    expect(mod.groupMessagesVisible("files-group", store.getState())).toBe(true);
    store.getState().setWorkspaceFileViewerGroupId("files-group");
    expect(mod.groupMessagesVisible("files-group", store.getState())).toBe(false);
    expect(mod.groupMessagesVisible("another-group", store.getState())).toBe(true);
    store.getState().setWorkspaceFileViewerGroupId("");
    expect(mod.groupMessagesVisible("files-group", store.getState())).toBe(true);
  });
});

describe("Group voice preferences", () => {
  beforeEach(() => {
    vi.resetModules();
    localStorageMock.clear();
  });

  it("restores each Group's mode and language after switching and reloading", async () => {
    let mod = await import("../../src/stores/useUIStore");
    mod.useUIStore
      .getState()
      .setChatVoicePreferences("A", {
        voiceCaptureMode: "document",
        voicePromptAutoRefine: true,
        voiceRecognitionLanguage: "ja-JP",
      });
    const recording = { ...mod.getChatSession("A", mod.useUIStore.getState().chatSessions) };
    mod.useUIStore
      .getState()
      .setChatVoicePreferences("B", {
        voiceCaptureMode: "instruction",
        voiceRecognitionLanguage: "zh-CN",
      });
    mod.useUIStore.getState().setChatVoicePreferences("A", { voiceCaptureMode: "prompt" });
    vi.resetModules();
    mod = await import("../../src/stores/useUIStore");
    const read = (id: string) => mod.getChatSession(id, mod.useUIStore.getState().chatSessions);
    expect(read("A")).toMatchObject({
      voiceCaptureMode: "prompt",
      voicePromptAutoRefine: true,
      voiceRecognitionLanguage: "ja-JP",
    });
    expect(read("B")).toMatchObject({
      voiceCaptureMode: "instruction",
      voicePromptAutoRefine: false,
      voiceRecognitionLanguage: "zh-CN",
    });
    expect(read("new")).toMatchObject({
      voiceCaptureMode: "prompt",
      voicePromptAutoRefine: false,
      voiceRecognitionLanguage: "",
    });
    expect(recording).toMatchObject({
      voiceCaptureMode: "document",
      voiceRecognitionLanguage: "ja-JP",
    });
  });

  it("keeps an explicit system-language choice separate from following the global default", async () => {
    const mod = await import("../../src/stores/useUIStore");
    mod.useUIStore.getState().setChatVoicePreferences("A", { voiceRecognitionLanguage: "auto" });
    const sessions = mod.useUIStore.getState().chatSessions;
    const effective = (id: string, fallback: string) =>
      mod.getChatSession(id, sessions).voiceRecognitionLanguage || fallback;
    expect(effective("A", "ja-JP")).toBe("auto");
    expect(effective("B", "ja-JP")).toBe("ja-JP");
    expect(effective("B", "en-US")).toBe("en-US");
    expect(localStorageMock.getItem("cccc-chat-sessions")).not.toContain('"B"');
  });

  it("uses safe defaults for malformed persisted preferences and keeps unrelated UI state", async () => {
    localStorageMock.setItem(
      "cccc-chat-sessions",
      JSON.stringify({
        A: {
          voiceCaptureMode: "invalid",
          voicePromptAutoRefine: "true",
          voiceRecognitionLanguage: {},
          workView: "terminals",
        },
      }),
    );
    const mod = await import("../../src/stores/useUIStore");
    expect(mod.getChatSession("A", mod.useUIStore.getState().chatSessions)).toMatchObject({
      voiceCaptureMode: "prompt",
      voicePromptAutoRefine: false,
      voiceRecognitionLanguage: "",
      workView: "terminals",
    });
  });
});
