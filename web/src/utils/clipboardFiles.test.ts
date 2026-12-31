import { describe, expect, it } from "vite-plus/test";
import { clipboardTransfer, transferFiles } from "./clipboardFiles";

const clipboardFileList = (data: DataTransfer | null | undefined) => transferFiles(data).files;

const clipboardFiles = (data: DataTransfer | null | undefined) => clipboardTransfer(data).files;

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

describe("folders in a paste or a drop", () => {
  type Item = { file: File | null; directory?: boolean; name?: string; entry?: "none" | "throws" };
  function handed(items: Item[], files: File[] = []) {
    return {
      items: items.map((item) => ({
        kind: "file",
        getAsFile: () => item.file,
        ...(item.entry === "none"
          ? {}
          : {
              webkitGetAsEntry: () => {
                if (item.entry === "throws") throw new Error("no entry");
                return { isDirectory: !!item.directory, name: item.name ?? item.file?.name ?? "" };
              },
            }),
      })),
      files,
    } as unknown as DataTransfer;
  }
  const report = new File(["hello"], "report.txt", { type: "text/plain" });
  // What a browser hands over for a folder: a file by that name that nobody can read.
  const ghost = new File([], "pictures");
  // An ordinary file from another place that happens to share the folder's name.
  const twin = new File(["a real file"], "pictures");

  it("names a folder apart and keeps a file that only shares its name", () => {
    const data = handed([
      { file: ghost, directory: true, name: "pictures" },
      { file: twin },
      { file: report },
    ]);
    expect(transferFiles(data)).toEqual({ files: [twin, report], folders: ["pictures"] });
    expect(clipboardTransfer(data)).toEqual({ files: [twin, report], folders: ["pictures"] });
  });

  it("reports a folder that came alone, where no file is left", () => {
    // The browser's file list holds the unreadable file too; it must not come back as a file.
    const data = handed([{ file: ghost, directory: true, name: "pictures" }], [ghost]);
    expect(transferFiles(data)).toEqual({ files: [], folders: ["pictures"] });
  });

  it("calls nothing a folder unless the browser does", () => {
    // No entry at all, or an entry that cannot be read: the item stays a file.
    expect(transferFiles(handed([{ file: ghost, entry: "none" }]))).toEqual({
      files: [ghost],
      folders: [],
    });
    expect(transferFiles(handed([{ file: twin, entry: "throws" }]))).toEqual({
      files: [twin],
      folders: [],
    });
    // The file list alone says nothing about folders.
    expect(transferFiles(handed([], [ghost, report]))).toEqual({
      files: [ghost, report],
      folders: [],
    });
  });

  it("reads each item on its own, so one that fails costs no other file", () => {
    const next = new File(["next"], "next.txt");
    const data = {
      items: [
        {
          kind: "file",
          getAsFile: () => ghost,
          webkitGetAsEntry: () => ({ isDirectory: true, name: "pictures" }),
        },
        {
          kind: "file",
          getAsFile: () => {
            throw new Error("unreadable");
          },
          webkitGetAsEntry: () => ({ isDirectory: false, name: "broken" }),
        },
        {
          kind: "file",
          getAsFile: () => next,
          webkitGetAsEntry: () => ({ isDirectory: false, name: "next.txt" }),
        },
      ],
      files: [],
    } as unknown as DataTransfer;
    expect(transferFiles(data, "drop")).toEqual({ files: [next], folders: ["pictures"] });
  });

  it("keeps a drop without folders on its file list, and a paste on its items, as before", () => {
    // The second item gives no file, though the list holds both.
    const data = handed([{ file: report }, { file: null }], [report, twin]);
    expect(transferFiles(data, "drop")).toEqual({ files: [report, twin], folders: [] });
    expect(transferFiles(data, "paste")).toEqual({ files: [report], folders: [] });
    // A drop with an empty list still takes what its items give.
    expect(transferFiles(handed([{ file: report }]), "drop")).toEqual({
      files: [report],
      folders: [],
    });
  });

  it("tells folders apart before repeated files are merged", () => {
    const again = new File(["hello"], "report.txt", { type: "text/plain" });
    const data = handed([
      { file: report },
      { file: ghost, directory: true, name: "report.txt" },
      { file: again },
    ]);
    expect(clipboardTransfer(data)).toEqual({ files: [report], folders: ["report.txt"] });
  });
});
