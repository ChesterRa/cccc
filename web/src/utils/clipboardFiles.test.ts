import { describe, expect, it } from "vite-plus/test";
import { clipboardFileList, clipboardFiles } from "./clipboardFiles";

function transfer(items: Array<{ kind: string; file: File | null }>, files: File[] = []) {
  return {
    items: items.map((item) => ({ kind: item.kind, getAsFile: () => item.file })),
    files,
  } as unknown as DataTransfer;
}

describe("clipboardFiles", () => {
  const shot = new File(["png"], "shot.png", { type: "image/png" });
  const notes = new File(["text"], "notes.txt", { type: "text/plain" });

  it("takes the files from the clipboard items and skips text", () => {
    const data = transfer([
      { kind: "string", file: null },
      { kind: "file", file: shot },
      { kind: "file", file: notes },
    ]);
    expect(clipboardFiles(data)).toEqual([shot, notes]);
  });

  it("falls back to the file list when the items hold no file", () => {
    expect(clipboardFiles(transfer([{ kind: "string", file: null }], [shot]))).toEqual([shot]);
  });

  it("lists a file once when the paste repeats it", () => {
    const again = new File(["png"], "shot.png", { type: "image/png" });
    const data = transfer([
      { kind: "file", file: shot },
      { kind: "file", file: again },
    ]);
    expect(clipboardFiles(data)).toEqual([shot]);
  });

  it("keeps every file of a paste in the plain list, even two that look alike", () => {
    // Same name, size and type, different content: two files the user chose.
    const again = new File(["xyz"], "shot.png", { type: "image/png" });
    const same = (list: File[]) => list.length === 2 && list[0] === shot && list[1] === again;
    expect(
      same(
        clipboardFileList(
          transfer([
            { kind: "file", file: shot },
            { kind: "file", file: again },
          ]),
        ),
      ),
    ).toBe(true);
    expect(same(clipboardFileList(transfer([], [shot, again])))).toBe(true);
  });

  it("gives nothing for a text-only paste or no clipboard", () => {
    expect(clipboardFiles(transfer([{ kind: "string", file: null }]))).toEqual([]);
    expect(clipboardFiles(null)).toEqual([]);
  });
});
