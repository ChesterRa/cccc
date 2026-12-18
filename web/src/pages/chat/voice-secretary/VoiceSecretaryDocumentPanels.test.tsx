// @vitest-environment happy-dom

import { readFileSync } from "node:fs";
import { URL as NodeURL } from "node:url";
import type { Window as HappyWindow } from "happy-dom";
import type { TFunction } from "i18next";
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import type { AssistantVoiceDocument } from "../../../types";
import { VoiceSecretaryDocumentListPanel } from "./VoiceSecretaryDocumentListPanel";
import { VoiceSecretaryWorkspacePanel } from "./VoiceSecretaryWorkspacePanel";

const t = ((key: string, options?: Record<string, unknown>) => {
  const overrides: Record<string, string> = {
    voiceSecretaryMarkdownBadge: "TYPE_CHIP",
    voiceSecretaryRepoBackedBadge: "STORAGE_CHIP",
  };
  let value = overrides[key] || String(options?.defaultValue || key);
  for (const [name, replacement] of Object.entries(options || {})) {
    value = value.split(`{{${name}}}`).join(String(replacement));
  }
  return value;
}) as unknown as TFunction;

const documents: AssistantVoiceDocument[] = [
  {
    document_id: "doc-1",
    document_path: "docs/voice/primary.md",
    title: "Primary notes",
    status: "active",
    workspace_path: "docs/voice/primary.md",
  },
  {
    document_id: "doc-2",
    document_path: "docs/voice/follow-up.md",
    title: "Follow-up",
    status: "active",
    workspace_path: "docs/voice/follow-up.md",
  },
];

describe("Voice Secretary document panels", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("shows live original text only for the viewed document and replaces it after stop", async () => {
    const livePreview = {
      id: "voice-stream-test",
      mode: "document" as const,
      phase: "interim" as const,
      documentPath: "docs/voice/primary.md",
      text: "第一句原文\n正在说的第二句",
      updatedAt: 100,
    };
    await act(async () =>
      root.render(workspacePanel({ view: "transcript", recording: true, livePreview })),
    );
    expect(host.querySelector("[data-voice-live-transcript]")?.textContent).toContain(
      livePreview.text,
    );
    await act(async () =>
      root.render(
        workspacePanel({
          view: "transcript",
          recording: true,
          livePreview: { ...livePreview, text: "继续识别" },
        }),
      ),
    );
    expect(host.querySelector("[data-voice-live-transcript]")?.textContent).toContain("继续识别");
    expect(host.textContent).not.toContain("正在说的第二句");
    await act(async () =>
      root.render(
        workspacePanel({
          view: "transcript",
          recording: true,
          livePreview: { ...livePreview, documentPath: "other.md" },
        }),
      ),
    );
    expect(host.querySelector("[data-voice-live-transcript]")).toBeNull();
    await act(async () =>
      root.render(
        workspacePanel({
          view: "transcript",
          recording: false,
          livePreview,
          transcriptItems: [
            { ...livePreview, id: "saved", phase: "final", text: "最终原文", createdAt: 100 },
          ],
        }),
      ),
    );
    expect(host.querySelector("[data-voice-live-transcript]")).toBeNull();
    expect(host.textContent).toContain("最终原文");
  });

  it("glows the whole workspace while recording and sweeps a beam while analyzing", async () => {
    const glow = () => host.querySelector("[data-voice-workspace-glow]");
    await act(async () => root.render(workspacePanel({ recording: false })));
    expect(glow()?.querySelector("[data-voice-document-panel]")).toBeTruthy();
    expect(glow()?.hasAttribute("data-active")).toBe(false);
    await act(async () => root.render(workspacePanel({ recording: true })));
    expect(glow()?.hasAttribute("data-active")).toBe(true);
    expect(glow()?.hasAttribute("data-processing")).toBe(false);
    await act(async () =>
      root.render(
        workspacePanel({
          recording: false,
          view: "transcript",
          transcriptItems: [
            {
              id: "final",
              mode: "document",
              phase: "final",
              text: "",
              updatedAt: 1,
              createdAt: 1,
              processingPhase: "separating_speakers",
            },
          ],
        }),
      ),
    );
    expect(glow()?.hasAttribute("data-processing")).toBe(true);
  });

  it("marks the default document with a badge and sets a default from the row menu", async () => {
    const onSelectDocument = vi.fn();
    const onSetCaptureTargetDocument = vi.fn();

    await act(async () => {
      root.render(
        <VoiceSecretaryDocumentListPanel
          actionBusy=""
          activeDocumentPath="docs/voice/primary.md"
          captureTargetDocumentPath="docs/voice/primary.md"
          creatingDocument={false}
          documents={documents}
          isDark={false}
          newDocumentTitleDraft=""
          t={t}
          documentKey={(document) => document.document_id}
          documentPath={(document) => document.document_path || ""}
          onCancelCreateDocument={vi.fn()}
          onCreateDocument={vi.fn()}
          onNewDocumentTitleChange={vi.fn()}
          onSelectDocument={onSelectDocument}
          onSetCaptureTargetDocument={onSetCaptureTargetDocument}
          onStartCreateDocument={vi.fn()}
        />,
      );
    });

    expect(host.textContent).not.toContain("docs/voice/primary.md");
    const badges = host.querySelectorAll("[data-voice-document-default]");
    expect(badges).toHaveLength(1);
    expect(badges[0]?.closest('[role="button"]')?.textContent).toContain("Primary notes");
    expect(host.querySelector("[data-voice-document-target]")).toBeNull();

    const triggers = host.querySelectorAll<HTMLButtonElement>('button[aria-haspopup="menu"]');
    expect(triggers).toHaveLength(2);
    const menuItem = async (trigger: HTMLButtonElement, label: string) => {
      await act(async () => trigger.click());
      return [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(
        (item) => item.textContent === label,
      );
    };

    const defaultItem = await menuItem(triggers[0]!, "Use by default");
    expect(defaultItem?.disabled).toBe(true);
    await act(async () => triggers[0]!.click());

    const availableItem = await menuItem(triggers[1]!, "Use by default");
    expect(availableItem?.disabled).toBe(false);
    await act(async () => availableItem?.click());
    expect(onSetCaptureTargetDocument).toHaveBeenCalledWith(documents[1]);
    expect(onSelectDocument).not.toHaveBeenCalled();
    expect(document.querySelector('[role="menu"]')).toBeNull();

    const documentRows = host.querySelectorAll<HTMLElement>('[role="button"]');
    expect(documentRows[0]?.tabIndex).toBe(0);
    await act(async () => {
      documentRows[0]?.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }),
      );
    });
    expect(onSelectDocument).toHaveBeenCalledWith(documents[0]);
    await act(async () => {
      documentRows[1]?.dispatchEvent(
        new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true }),
      );
    });
    expect(onSelectDocument).toHaveBeenCalledWith(documents[1]);
  });

  it("reserves no document-sized space for the empty hint on phones", async () => {
    const style = document.createElement("style");
    style.textContent = readFileSync(
      new NodeURL("./voiceWorkspaceMobile.css", import.meta.url),
      "utf8",
    );
    const { happyDOM } = window as unknown as HappyWindow;
    const viewport = { width: window.innerWidth, height: window.innerHeight };
    happyDOM.setViewport({ width: 360, height: 740 });
    document.head.append(style);
    try {
      await act(async () => root.render(workspacePanel({ documentDraft: "" })));
      const hint = host.querySelector("[data-voice-document-empty]")!;
      expect(getComputedStyle(hint).flexBasis).toBe("auto");
      expect(getComputedStyle(hint.querySelector("svg")!).display).toBe("none");
      await act(async () => root.render(workspacePanel({ view: "transcript" })));
      const transcript = host.querySelector(".voice-document-content")!;
      expect(getComputedStyle(transcript).flexBasis).not.toBe("auto");
    } finally {
      style.remove();
      happyDOM.setViewport(viewport);
    }
  });

  it("shows the load failure instead of an empty document and offers a retry", async () => {
    const retry = vi.fn();
    await act(async () =>
      root.render(
        workspacePanel({
          documentDraft: "",
          documentError: "Cannot load the document",
          onLoadLatestDocument: retry,
        }),
      ),
    );
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("Cannot load the document");
    expect(host.querySelector("[data-voice-document-empty]")).toBeNull();
    const retryButton = Array.from(host.querySelectorAll("button")).find(
      (button) => button.textContent === "Load latest",
    );
    expect(retryButton).toBeTruthy();
    await act(async () => retryButton!.click());
    expect(retry).toHaveBeenCalledOnce();
  });

  it("does not offer Load latest for an unavailable document", async () => {
    await act(async () =>
      root.render(
        workspacePanel({
          documentConflict: "unavailable",
          documentRemoteChanged: true,
          documentEditing: true,
          documentHasUnsavedEdits: true,
        }),
      ),
    );
    expect(
      Array.from(host.querySelectorAll("button")).some(
        (button) => button.textContent === "Load latest",
      ),
    ).toBe(false);
    expect(
      Array.from(host.querySelectorAll("button")).find(
        (button) => button.textContent === "Save edits",
      )?.disabled,
    ).toBe(true);
  });

  it("only offers overwrite for a content conflict", async () => {
    const overwrite = vi.fn();
    await act(async () =>
      root.render(workspacePanel({ documentConflict: "content", onOverwriteDocument: overwrite })),
    );
    const button = Array.from(host.querySelectorAll("button")).find(
      (item) => item.textContent === "voiceSecretaryOverwriteWithDraft",
    );
    expect(button).toBeTruthy();
    await act(async () => button!.click());
    expect(overwrite).toHaveBeenCalledOnce();
    await act(async () =>
      root.render(workspacePanel({ documentConflict: "target", onOverwriteDocument: overwrite })),
    );
    expect(
      Array.from(host.querySelectorAll("button")).some(
        (item) => item.textContent === "voiceSecretaryOverwriteWithDraft",
      ),
    ).toBe(false);
  });

  it("keeps status and the repo path in one plain meta line, with secondary actions in a menu", async () => {
    await act(async () => {
      root.render(workspacePanel());
    });

    expect(host.textContent).not.toContain("TYPE_CHIP");
    expect(host.textContent).not.toContain("STORAGE_CHIP");
    const meta = host.querySelector("[data-voice-document-meta]");
    expect(meta?.textContent).toContain("Default document");
    expect(meta?.textContent).toContain("docs/voice/primary.md");
    expect(meta?.querySelector("button")).toBeNull();
    expect(host.textContent).not.toContain("Quote in chat");

    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-voice-document-more]")!.click(),
    );
    const quoteAction = Array.from(document.body.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("Quote in chat"),
    );
    expect(quoteAction?.querySelector(".lucide-message-square-quote")).toBeTruthy();

    await act(async () => {
      root.render(
        workspacePanel({
          activeDocumentPath: "",
          activeDocumentWritePath: "",
          captureTargetDocumentPath: "",
          documentDraft: "",
        }),
      );
    });
    expect(host.textContent).toContain("Auto-create on transcript");
    expect(host.querySelector("[data-voice-document-empty]")).not.toBeNull();
    expect(host.querySelector("[data-voice-document-more]")).toBeNull();
    expect(host.textContent).not.toContain("Waiting for transcript");
  });
});

function workspacePanel(
  overrides: Partial<ComponentProps<typeof VoiceSecretaryWorkspacePanel>> = {},
) {
  return (
    <VoiceSecretaryWorkspacePanel
      documentError=""
      documentConflict={null}
      onOverwriteDocument={() => {}}
      activeDocumentPath="docs/voice/primary.md"
      activeDocumentWritePath="docs/voice/primary.md"
      actionBusy=""
      captureTargetDocumentPath="docs/voice/primary.md"
      documentDisplayTitle="Primary notes"
      documentDraft="# Notes"
      documentEditing={false}
      documentHasUnsavedEdits={false}
      documentLoading={false}
      documentRemoteChanged={false}
      isDark={false}
      recording={false}
      recordingAudioLevel={() => 0}
      t={t}
      transcriptItems={[]}
      view="document"
      onChangeView={vi.fn()}
      onArchiveDocument={vi.fn()}
      onClearTranscript={vi.fn()}
      onDownloadDocument={vi.fn()}
      onEditDocumentChange={vi.fn()}
      onLoadLatestDocument={vi.fn()}
      onQuoteDocument={vi.fn()}
      onSaveDocument={vi.fn()}
      onToggleDocumentEditing={vi.fn()}
      formatTime={(value) => String(value)}
      formatFullTime={(value) => String(value)}
      normalizeTranscriptText={(value) => value}
      {...overrides}
    />
  );
}
