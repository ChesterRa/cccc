import { getChangeKey, type ChangeData, type HunkData } from "react-diff-view";
import type { WorkspaceDiffSide } from "../../services/api/workspace";

/** One line of a diff as a note keeps it, so the note still reads after the diff has moved on. */
export type DiffNoteLine = {
  /** The line's identity within its diff: N, I or D with the old or new line number. */
  key: string;
  kind: "insert" | "delete" | "normal";
  oldLine: number | null;
  newLine: number | null;
  content: string;
};

/** A comment on one line, or one run of lines, of a file's diff. */
export type DiffNote = {
  id: string;
  /** Path within the workspace, as the Changes list names the file. */
  path: string;
  side: WorkspaceDiffSide;
  /** The noted lines in diff order; never empty. */
  lines: DiffNoteLine[];
  text: string;
  createdAt: number;
};

/** The words a message needs, in the language of whoever sends it. */
export type DiffNoteLabels = {
  heading: (count: number) => string;
  staged: string;
  removed: (line: string) => string;
  more: (count: number) => string;
  /** Marks a line cut short, with how many characters were left out. */
  cut: (count: number) => string;
};

/** Longer runs are cut in the message; the reference still names the whole range. */
export const MAX_SNIPPET_LINES = 20;
/** A minified or generated line would otherwise fill the message on its own. */
export const MAX_SNIPPET_LINE_CHARS = 240;

function noteLine(change: ChangeData): DiffNoteLine {
  const key = getChangeKey(change);
  if (change.type === "insert")
    return {
      key,
      kind: "insert",
      oldLine: null,
      newLine: change.lineNumber,
      content: change.content,
    };
  if (change.type === "delete")
    return {
      key,
      kind: "delete",
      oldLine: change.lineNumber,
      newLine: null,
      content: change.content,
    };
  return {
    key,
    kind: "normal",
    oldLine: change.oldLineNumber,
    newLine: change.newLineNumber,
    content: change.content,
  };
}

/**
 * The lines from one end of a selection to the other, in diff order. Both ends must be in the
 * same hunk: the lines between two hunks are not part of the diff, so a snippet spanning them
 * would silently leave them out.
 */
export function diffNoteLines(
  hunks: readonly HunkData[],
  startKey: string,
  endKey: string,
): DiffNoteLine[] | null {
  for (const hunk of hunks) {
    const keys = hunk.changes.map(getChangeKey);
    const start = keys.indexOf(startKey);
    const end = keys.indexOf(endKey);
    if (start < 0 && end < 0) continue;
    if (start < 0 || end < 0) return null;
    return hunk.changes.slice(Math.min(start, end), Math.max(start, end) + 1).map(noteLine);
  }
  return null;
}

/** The line a note is drawn after: the last of its lines. */
export function diffNoteAnchorKey(note: Pick<DiffNote, "lines">): string {
  return note.lines[note.lines.length - 1]?.key ?? "";
}

/**
 * Where a note points in the file. A reader opens the file as it is now, so the new line
 * numbers are used; lines that only exist before the change fall back to their old numbers.
 */
export function diffNoteReference(note: Pick<DiffNote, "lines">): {
  line: number;
  endLine: number;
  removed: boolean;
} {
  const current = note.lines.flatMap((line) => (line.newLine === null ? [] : [line.newLine]));
  if (current.length)
    return { line: current[0], endLine: current[current.length - 1], removed: false };
  const old = note.lines.flatMap((line) => (line.oldLine === null ? [] : [line.oldLine]));
  return { line: old[0] ?? 0, endLine: old[old.length - 1] ?? 0, removed: true };
}

/** The lines a note is about, as the reader counts them: "12" or "12-18". */
export function diffNoteRange(note: Pick<DiffNote, "lines">): string {
  const { line, endLine } = diffNoteReference(note);
  return endLine > line ? `${line}-${endLine}` : `${line}`;
}

/** By file, then by position in the file, then in the order written. */
export function sortDiffNotes(notes: readonly DiffNote[]): DiffNote[] {
  return [...notes].sort(
    (left, right) =>
      left.path.localeCompare(right.path) ||
      diffNoteReference(left).line - diffNoteReference(right).line ||
      left.createdAt - right.createdAt,
  );
}

const PREFIX = { insert: "+", delete: "-", normal: " " } as const;

function snippet(lines: readonly DiffNoteLine[], labels: DiffNoteLabels): string {
  const shown = lines.slice(0, MAX_SNIPPET_LINES).map((line) => {
    // Counted in characters, not UTF-16 units, so a cut never splits one.
    const characters = Array.from(line.content);
    const content =
      characters.length > MAX_SNIPPET_LINE_CHARS
        ? characters.slice(0, MAX_SNIPPET_LINE_CHARS).join("") +
          labels.cut(characters.length - MAX_SNIPPET_LINE_CHARS)
        : line.content;
    return PREFIX[line.kind] + content;
  });
  if (lines.length > shown.length) shown.push(labels.more(lines.length - shown.length));
  // A fence longer than any run of backticks in the code cannot be closed by the code.
  const longest = Math.max(2, ...[...shown.join("\n").matchAll(/`+/g)].map((run) => run[0].length));
  const fence = "`".repeat(longest + 1);
  return [`${fence}diff`, ...shown, fence].join("\n");
}

function reference(note: DiffNote, labels: DiffNoteLabels): string {
  const { line, endLine, removed } = diffNoteReference(note);
  const range = diffNoteRange(note);
  // `path:line` in inline code is the form a message turns into a link to the file. The end
  // of a range stays outside the code, where the link parser leaves it alone.
  // A bare file name is not taken for a path in a message, so a file at the workspace root is
  // written as "./name".
  const path = note.path.includes("/") ? note.path : `./${note.path}`;
  const where = removed
    ? `\`${path}\` (${labels.removed(range)})`
    : `\`${path}:${line}\`${endLine > line ? `-${endLine}` : ""}`;
  return note.side === "staged" ? `${where} (${labels.staged})` : where;
}

/** Every note as one message: where it is, the diff lines it is about, and the comment. */
export function formatDiffNotesMessage(notes: readonly DiffNote[], labels: DiffNoteLabels): string {
  const blocks = sortDiffNotes(notes).map((note, index) =>
    [
      `${index + 1}. ${reference(note, labels)}`,
      snippet(note.lines, labels),
      note.text.trim(),
    ].join("\n"),
  );
  return [labels.heading(blocks.length), ...blocks].join("\n\n");
}
