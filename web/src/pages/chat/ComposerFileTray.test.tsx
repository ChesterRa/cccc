// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { fileURLToPath, URL as NodeURL } from "node:url";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import {
  COMPOSER_DRAFT_MESSAGE_KEY,
  draftMessageKey,
  useAttachmentPreviewStore,
} from "../../stores/useAttachmentPreviewStore";
import { ComposerFileTray } from "./ComposerFileTray";

describe("ComposerFileTray", () => {
  const host = document.createElement("div");
  let root: Root;
  const file = (name: string) => new File(["fixture"], name, { type: "text/plain" });
  const render = (files: File[], onRemove = vi.fn()) =>
    act(async () =>
      root.render(
        <ComposerFileTray
          groupId="g1"
          files={files}
          onRemove={onRemove}
          removeLabel={(item) => `Remove ${item.name}`}
        />,
      ),
    );
  const names = () =>
    [...host.querySelectorAll("[data-composer-file-preview]")].map((item) =>
      item.querySelector("[title]")?.getAttribute("title"),
    );

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("takes no room at all while nothing is attached", async () => {
    await render([]);

    expect(host.innerHTML).toBe("");
  });

  it("shows each waiting file once, in the order it was attached", async () => {
    await render([file("notes.md"), file("plan.txt"), file("notes.md")]);

    expect(names()).toEqual(["notes.md", "plan.txt", "notes.md"]);
  });

  it("removes the file whose own button was pressed, even among files of the same name", async () => {
    const onRemove = vi.fn();
    await render([file("notes.md"), file("plan.txt"), file("notes.md")], onRemove);
    const buttons = [...host.querySelectorAll<HTMLButtonElement>('button[aria-label^="Remove "]')];
    expect(buttons.map((button) => button.getAttribute("aria-label"))).toEqual([
      "Remove notes.md",
      "Remove plan.txt",
      "Remove notes.md",
    ]);

    await act(async () => buttons[2].click());
    await act(async () => buttons[1].click());

    expect(onRemove.mock.calls).toEqual([[2], [1]]);
  });

  it("lays waiting files out in-flow inside the composer without floating drift rules", async () => {
    await render([file("notes.md"), file("plan.txt")]);
    const tray = host.querySelector<HTMLElement>("[data-composer-file-tray]")!;
    expect(tray.classList.contains("flex-wrap")).toBe(true);
    expect(tray.classList.contains("overflow-y-auto")).toBe(true);
    expect(tray.classList.contains("composer-file-tray")).toBe(false);

    const css = readFileSync(
      fileURLToPath(new NodeURL("../../styles/chatComposer.css", import.meta.url)),
      "utf8",
    );
    expect(css).not.toContain(".composer-file-tray");
    expect(css).not.toContain("composer-file-drift");
  });

  it("keeps a picture open while another draft's tray shares the page", async () => {
    // A question card's tray sits beside the composer's; each keeps its own viewer, so opening
    // a picture in one neither closes nor replaces it from the other.
    const original = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
    Object.assign(URL, {
      createObjectURL: (item: Blob) => `blob:${(item as File).name}`,
      revokeObjectURL: () => {},
    });
    const image = (name: string) => new File(["png"], name, { type: "image/png" });
    const both = (composer: File[], card: File[]) =>
      act(async () =>
        root.render(
          <>
            <ComposerFileTray groupId="g1" files={composer} />
            <ComposerFileTray groupId="g1" files={card} draftKey={draftMessageKey("card")} />
          </>,
        ),
      );
    const open = (name: string) =>
      act(async () =>
        host.querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`)!.click(),
      );
    try {
      await both([image("composer.png")], []);
      await open("composer.png");
      expect(useAttachmentPreviewStore.getState().viewing).toMatchObject({
        panelGroupId: "g1",
        messageKey: COMPOSER_DRAFT_MESSAGE_KEY,
        index: 0,
      });
      await act(async () => useAttachmentPreviewStore.getState().close());

      await both([image("composer.png")], [image("card.png")]);
      await open("card.png");
      expect(useAttachmentPreviewStore.getState().viewing).toMatchObject({
        panelGroupId: "g1",
        messageKey: draftMessageKey("card"),
        index: 0,
      });
    } finally {
      Object.assign(URL, { createObjectURL: original.create, revokeObjectURL: original.revoke });
      useAttachmentPreviewStore.setState({ sets: {}, viewing: null });
    }
  });

  it("closes the picture of a tray that leaves the page, and only that one", async () => {
    // A question card's tray goes when the request is answered elsewhere or withdrawn, and its
    // pictures' local addresses go with it; the composer's open picture stays.
    const original = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
    Object.assign(URL, {
      createObjectURL: (item: Blob) => `blob:${(item as File).name}`,
      revokeObjectURL: () => {},
    });
    const composer = [new File(["png"], "composer.png", { type: "image/png" })];
    const card = [new File(["png"], "card.png", { type: "image/png" })];
    const show = (withCard: boolean) =>
      act(async () =>
        root.render(
          <>
            <ComposerFileTray groupId="g1" files={composer} />
            {withCard ? (
              <ComposerFileTray groupId="g1" files={card} draftKey={draftMessageKey("card")} />
            ) : null}
          </>,
        ),
      );
    const open = (name: string) =>
      act(async () =>
        host.querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`)!.click(),
      );
    try {
      await show(true);
      await open("card.png");
      expect(useAttachmentPreviewStore.getState().viewing?.messageKey).toBe(
        draftMessageKey("card"),
      );
      await show(false);
      expect(useAttachmentPreviewStore.getState().viewing).toBeNull();

      await show(true);
      await open("composer.png");
      await show(false);
      expect(useAttachmentPreviewStore.getState().viewing).toMatchObject({
        panelGroupId: "g1",
        messageKey: COMPOSER_DRAFT_MESSAGE_KEY,
        index: 0,
      });
    } finally {
      Object.assign(URL, { createObjectURL: original.create, revokeObjectURL: original.revoke });
      useAttachmentPreviewStore.setState({ sets: {}, viewing: null });
    }
  });
});
