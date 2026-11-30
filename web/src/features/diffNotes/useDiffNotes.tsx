import { type ReactNode, useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { getChangeKey, type GutterOptions, type HunkData } from "react-diff-view";
import type { WorkspaceDiffSide } from "../../services/api/workspace";
import { DiffNoteCard, DiffNoteEditor } from "./DiffNoteWidgets";
import { type DiffNote, diffNoteAnchorKey, diffNoteLines, diffNoteRange } from "./diffNotesModel";
import { diffNotesScope, useDiffNotesStore } from "./diffNotesStore";

const NO_NOTES: DiffNote[] = [];

/** A note being written: new on a run of lines, or a saved one being reworded. */
type Draft = { startKey: string; endKey: string; editingId: string; text: string };

/** A saved note is drawn in the diff only while the lines it quotes are still there. */
function inDiff(note: DiffNote, contentByKey: ReadonlyMap<string, string>): boolean {
  return note.lines.every((line) => contentByKey.get(line.key) === line.content);
}

/**
 * Notes for the diff on screen: what to draw under which line, which line numbers start or
 * extend a note, and the notes of this file that the current diff no longer contains.
 */
export function useDiffNotes(args: {
  groupId: string;
  scopeKey: string;
  path: string;
  side: WorkspaceDiffSide;
  hunks: readonly HunkData[];
}) {
  const { groupId, scopeKey, path, side, hunks } = args;
  const { t } = useTranslation("chat");
  const scope = diffNotesScope(groupId, scopeKey);
  const all = useDiffNotesStore((state) => state.notes[scope] ?? NO_NOTES);
  const add = useDiffNotesStore((state) => state.add);
  const update = useDiffNotesStore((state) => state.update);
  const remove = useDiffNotesStore((state) => state.remove);
  const [draft, setDraft] = useState<Draft | null>(null);
  // A note half written belongs to the diff it was started on.
  useEffect(() => setDraft(null), [scope, path, side]);

  const contentByKey = useMemo(() => {
    const map = new Map<string, string>();
    for (const hunk of hunks)
      for (const change of hunk.changes) map.set(getChangeKey(change), change.content);
    return map;
  }, [hunks]);
  const here = useMemo(
    () => all.filter((note) => note.path === path && note.side === side),
    [all, path, side],
  );
  const drawn = useMemo(
    () => here.filter((note) => inDiff(note, contentByKey)),
    [here, contentByKey],
  );
  const draftLines = useMemo(
    () => (draft && !draft.editingId ? diffNoteLines(hunks, draft.startKey, draft.endKey) : null),
    [draft, hunks],
  );

  const pick = useCallback(
    (key: string, extend: boolean) =>
      setDraft((current) => {
        // Shift on another line number of the same hunk stretches the note being written.
        if (extend && current && !current.editingId) {
          return diffNoteLines(hunks, current.startKey, key)
            ? { ...current, endKey: key }
            : current;
        }
        return { startKey: key, endKey: key, editingId: "", text: "" };
      }),
    [hunks],
  );
  const save = useCallback(() => {
    if (!draft) return;
    if (draft.editingId) update(scope, draft.editingId, draft.text);
    else if (draftLines) add(scope, { path, side, lines: draftLines, text: draft.text });
    setDraft(null);
  }, [add, draft, draftLines, path, scope, side, update]);

  const widgets = useMemo(() => {
    const byAnchor = new Map<string, ReactNode[]>();
    const put = (key: string, node: ReactNode) =>
      byAnchor.set(key, [...(byAnchor.get(key) ?? []), node]);
    const editor = (range: string, canExtend: boolean) => (
      <DiffNoteEditor
        key="editor"
        range={range}
        text={draft?.text ?? ""}
        canExtend={canExtend}
        onText={(text) => setDraft((current) => (current ? { ...current, text } : current))}
        onSave={save}
        onCancel={() => setDraft(null)}
      />
    );
    for (const note of drawn) {
      put(
        diffNoteAnchorKey(note),
        draft?.editingId === note.id ? (
          editor(diffNoteRange(note), false)
        ) : (
          <DiffNoteCard
            key={note.id}
            note={note}
            onEdit={() =>
              setDraft({ startKey: "", endKey: "", editingId: note.id, text: note.text })
            }
            onDelete={() => remove(scope, note.id)}
          />
        ),
      );
    }
    if (draftLines)
      put(
        diffNoteAnchorKey({ lines: draftLines }),
        editor(diffNoteRange({ lines: draftLines }), true),
      );
    return Object.fromEntries(
      [...byAnchor].map(([key, nodes]) => [
        key,
        <div key={key} className="workspace-diff-notes">
          {nodes}
        </div>,
      ]),
    );
  }, [draft, draftLines, drawn, remove, save, scope]);

  const renderGutter = useCallback(
    ({ change, side: gutterSide, renderDefault }: GutterOptions) => {
      // One key per line: on the side that carries the line's own number.
      const own = change.type === "delete" ? "old" : "new";
      if (gutterSide !== own) return renderDefault();
      const key = getChangeKey(change);
      const line = change.type === "normal" ? change.newLineNumber : change.lineNumber;
      return (
        <button
          type="button"
          className="workspace-diff-line-key"
          data-diff-note-line={key}
          aria-label={t("workspaceNotes.addOnLine", { line })}
          title={t("workspaceNotes.addOnLine", { line })}
          onClick={(event) => pick(key, event.shiftKey)}
        >
          {renderDefault()}
        </button>
      );
    },
    [pick, t],
  );

  return {
    widgets,
    renderGutter,
    /** Lines of the note being written, to mark them in the diff. */
    selectedChanges: draftLines?.map((line) => line.key) ?? [],
    /** Notes of this file whose lines the diff on screen no longer has. */
    staleIds: here.filter((note) => !drawn.includes(note)).map((note) => note.id),
  };
}
