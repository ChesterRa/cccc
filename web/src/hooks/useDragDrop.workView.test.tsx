// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vite-plus/test";
import { useComposerStore, useUIStore } from "../stores";
import { useDragDrop } from "./useDragDrop";

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

let appendFiles: ((files: File[], folders?: readonly string[]) => void) | null = null;

function Harness({ groupId }: { groupId: string }) {
  const { handleAppendComposerFiles } = useDragDrop({ selectedGroupId: groupId });
  appendFiles = handleAppendComposerFiles;
  return null;
}

describe("useDragDrop keeps the terminals view when files are added", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(async () => {
    appendFiles = null;
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    useComposerStore.setState({
      activeGroupId: "g1",
      composerText: "existing draft",
      composerFiles: [],
    });
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await act(async () => {
      root.render(<Harness groupId="g1" />);
    });
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    useUIStore.getState().setGroupWorkView("g1", "messages");
    useComposerStore.setState({ composerFiles: [], composerText: "" });
  });

  it("stays in the terminals view and keeps the draft when a valid file is attached", async () => {
    const file = new File(["hello"], "report.txt", { type: "text/plain" });
    await act(async () => {
      appendFiles!([file]);
    });
    expect(useUIStore.getState().chatSessions.g1?.workView).toBe("terminals");
    expect(useComposerStore.getState().composerText).toBe("existing draft");
    expect(useComposerStore.getState().composerFiles).toHaveLength(1);
  });

  it("stays in terminals view when every dropped file is rejected as oversized", async () => {
    const oversized = { name: "huge.bin", size: 101 * 1024 * 1024 } as File;
    await act(async () => {
      appendFiles!([oversized]);
    });
    expect(useUIStore.getState().chatSessions.g1?.workView).toBe("terminals");
    expect(useComposerStore.getState().composerFiles).toHaveLength(0);
  });

  it("says which folders were set aside and keeps every file, one named like a folder included", async () => {
    const file = new File(["hello"], "report.txt", { type: "text/plain" });
    // An ordinary file that happens to share the folder's name.
    const twin = new File(["a real file"], "pictures");
    await act(async () => {
      appendFiles!([file, twin], ["pictures"]);
    });
    expect(useComposerStore.getState().composerFiles).toEqual([file, twin]);
    expect(useUIStore.getState().errorMsg).toContain("pictures");
  });

  it("puts a folder and an oversized file into one notice, where a second would replace the first", async () => {
    const oversized = { name: "huge.bin", size: 101 * 1024 * 1024 } as File;
    const file = new File(["hello"], "report.txt", { type: "text/plain" });
    await act(async () => {
      appendFiles!([oversized, file], ["pictures"]);
    });
    expect(useComposerStore.getState().composerFiles).toEqual([file]);
    const notice = useUIStore.getState().errorMsg;
    expect(notice).toContain("pictures");
    expect(notice).toContain("huge.bin");
  });

  it("says so when only a folder came, and adds nothing", async () => {
    await act(async () => {
      appendFiles!([], ["pictures", "notes"]);
    });
    expect(useComposerStore.getState().composerFiles).toEqual([]);
    expect(useUIStore.getState().errorMsg).toContain("pictures, notes");
  });
});
