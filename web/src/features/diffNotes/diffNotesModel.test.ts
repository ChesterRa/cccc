import { parseDiff } from "react-diff-view";
import { describe, expect, it } from "vite-plus/test";

import { findMessageInlinePathRanges } from "../../utils/messagePaths";
import {
  type DiffNote,
  diffNoteLines,
  diffNoteReference,
  formatDiffNotesMessage,
  sortDiffNotes,
} from "./diffNotesModel";

const PATCH = `diff --git a/src/a.ts b/src/a.ts
index 1111111..2222222 100644
--- a/src/a.ts
+++ b/src/a.ts
@@ -1,4 +1,5 @@
 const a = 1;
-const b = 2;
+const b = 3;
+const c = 4;
 export { a };
@@ -20,3 +21,3 @@
 function tail() {
-  return 1;
+  return 2;
 }
`;
const [file] = parseDiff(PATCH);
const LABELS = {
  heading: (count: number) => `Notes on the changes (${count})`,
  staged: "staged",
  removed: (line: string) => `removed line ${line}`,
  more: (count: number) => `… ${count} more lines`,
  cut: (count: number) => `… (+${count} chars)`,
};
const note = (over: Partial<DiffNote>): DiffNote => ({
  id: "n1",
  path: "src/a.ts",
  side: "worktree",
  lines: diffNoteLines(file.hunks, "I2", "I2")!,
  text: "Why 3?",
  createdAt: 1,
  ...over,
});

describe("diffNoteLines", () => {
  it("takes one line with both of its numbers and its text", () => {
    expect(diffNoteLines(file.hunks, "N1", "N1")).toEqual([
      { key: "N1", kind: "normal", oldLine: 1, newLine: 1, content: "const a = 1;" },
    ]);
    expect(diffNoteLines(file.hunks, "D2", "D2")).toEqual([
      { key: "D2", kind: "delete", oldLine: 2, newLine: null, content: "const b = 2;" },
    ]);
  });

  it("takes every line between two ends, whichever was chosen first", () => {
    const keys = (lines: ReturnType<typeof diffNoteLines>) => lines?.map((line) => line.key);
    expect(keys(diffNoteLines(file.hunks, "D2", "I3"))).toEqual(["D2", "I2", "I3"]);
    expect(keys(diffNoteLines(file.hunks, "I3", "D2"))).toEqual(["D2", "I2", "I3"]);
  });

  it("refuses a range that crosses the gap between two hunks or names an unknown line", () => {
    // The lines between hunks are not in the diff, so such a snippet would hide what it skips.
    expect(diffNoteLines(file.hunks, "I3", "D21")).toBeNull();
    expect(diffNoteLines(file.hunks, "I2", "I99")).toBeNull();
  });
});

describe("diffNoteReference", () => {
  it("points at the file as it is now: the new line numbers of the noted lines", () => {
    expect(diffNoteReference(note({}))).toEqual({ line: 2, endLine: 2, removed: false });
    expect(diffNoteReference(note({ lines: diffNoteLines(file.hunks, "D2", "I3")! }))).toEqual({
      line: 2,
      endLine: 3,
      removed: false,
    });
  });

  it("falls back to the old numbers for lines that exist only before the change", () => {
    expect(diffNoteReference(note({ lines: diffNoteLines(file.hunks, "D2", "D2")! }))).toEqual({
      line: 2,
      endLine: 2,
      removed: true,
    });
  });
});

describe("formatDiffNotesMessage", () => {
  it("writes each note as a file reference, the diff lines it is about, and the comment", () => {
    const text = formatDiffNotesMessage(
      [
        note({ id: "a", text: "Why 3?" }),
        note({
          id: "b",
          lines: diffNoteLines(file.hunks, "D21", "I22")!,
          text: "Explain the\nnew return value.",
        }),
      ],
      LABELS,
    );

    expect(text).toBe(
      [
        "Notes on the changes (2)",
        "",
        "1. `src/a.ts:2`",
        "```diff",
        "+const b = 3;",
        "```",
        "Why 3?",
        "",
        "2. `src/a.ts:22`",
        "```diff",
        "-  return 1;",
        "+  return 2;",
        "```",
        "Explain the",
        "new return value.",
      ].join("\n"),
    );
  });

  it("writes references the chat already turns into links to the file", () => {
    const text = formatDiffNotesMessage(
      [note({ lines: diffNoteLines(file.hunks, "D2", "I3")! })],
      LABELS,
    );
    const reference = /`([^`]+)`/.exec(text)![1];

    expect(text).toContain("1. `src/a.ts:2`-3");
    // The same parser the message bubble uses: the reference opens src/a.ts.
    expect(findMessageInlinePathRanges(reference, "/repo").map((range) => range.path)).toEqual([
      "src/a.ts",
    ]);
  });

  it("writes a file at the workspace root in the form the chat links too", () => {
    // A bare name is not taken for a path in a message; "./name" is.
    const text = formatDiffNotesMessage(
      [note({ path: "README.md" }), note({ id: "zh", path: "说明.md" })],
      LABELS,
    );
    const references = [...text.matchAll(/`([^`\n]+)`/g)].map((match) => match[1]);

    expect(references).toEqual(["./README.md:2", "./说明.md:2"]);
    expect(
      references.map((reference) =>
        findMessageInlinePathRanges(reference, "/repo").map((range) => range.path),
      ),
    ).toEqual([["README.md"], ["说明.md"]]);
  });

  it("cuts a very long line in the snippet and says how much is missing", () => {
    const lines = [
      {
        key: "I2",
        kind: "insert" as const,
        oldLine: null,
        newLine: 2,
        content: `start-${"y".repeat(5000)}-end`,
      },
    ];
    const text = formatDiffNotesMessage([note({ lines })], LABELS);
    const snippetLine = text.split("\n").find((line) => line.startsWith("+start-"))!;

    expect(snippetLine.length).toBeLessThan(260);
    expect(snippetLine).toMatch(/y… \(\+4770 chars\)$/);
    expect(text.length).toBeLessThan(600);
  });

  it("says when the noted lines were removed or come from the staged diff", () => {
    const removed = formatDiffNotesMessage(
      [note({ lines: diffNoteLines(file.hunks, "D2", "D2")! })],
      LABELS,
    );
    const staged = formatDiffNotesMessage([note({ side: "staged" })], LABELS);

    expect(removed).toContain("1. `src/a.ts` (removed line 2)");
    expect(staged).toContain("1. `src/a.ts:2` (staged)");
  });

  it("keeps a long snippet short and says how much it left out", () => {
    const lines = Array.from({ length: 40 }, (_, index) => ({
      key: `I${index + 1}`,
      kind: "insert" as const,
      oldLine: null,
      newLine: index + 1,
      content: `line ${index + 1}`,
    }));
    const text = formatDiffNotesMessage([note({ lines })], LABELS);

    expect(text).toContain("+line 20\n… 20 more lines\n```");
    expect(text).not.toContain("+line 21");
    expect(text).toContain("`src/a.ts:1`-40");
  });

  it("fences code that itself contains a fence so the message cannot be broken open", () => {
    const lines = [
      { key: "I1", kind: "insert" as const, oldLine: null, newLine: 1, content: "```js" },
    ];
    const text = formatDiffNotesMessage([note({ lines })], LABELS);

    expect(text).toContain("````diff\n+```js\n````");
  });

  it("orders notes by file, then by where they are in the file", () => {
    const ordered = sortDiffNotes([
      note({ id: "late", lines: diffNoteLines(file.hunks, "I22", "I22")!, createdAt: 1 }),
      note({ id: "other", path: "src/b.ts", createdAt: 2 }),
      note({ id: "early", createdAt: 3 }),
    ]);

    expect(ordered.map((item) => item.id)).toEqual(["early", "late", "other"]);
  });
});
