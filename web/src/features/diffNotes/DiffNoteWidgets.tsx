import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { type DiffNote, diffNoteRange } from "./diffNotesModel";

const keyClass =
  "rounded px-2 py-1 text-xs text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]";

/** Where a note is being written, shown in the diff under the last line it is about. */
export function DiffNoteEditor({
  range,
  text,
  canExtend,
  onText,
  onSave,
  onCancel,
}: {
  range: string;
  text: string;
  /** A new note can still take more lines; a saved one keeps the lines it has. */
  canExtend: boolean;
  onText: (text: string) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation("chat");
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => field.current?.focus({ preventScroll: true }), []);
  return (
    <div className="workspace-diff-note" data-diff-note-editor>
      <div className="mb-1 text-xs text-[var(--color-text-secondary)]">
        {t("workspaceNotes.lines", { range })}
        {canExtend ? ` · ${t("workspaceNotes.shiftHint")}` : ""}
      </div>
      <textarea
        ref={field}
        value={text}
        rows={3}
        aria-label={t("workspaceNotes.placeholder")}
        placeholder={t("workspaceNotes.placeholder")}
        className="glass-input block w-full resize-y rounded-lg px-2 py-1.5 font-sans text-sm"
        onChange={(event) => onText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") onCancel();
          if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) onSave();
        }}
      />
      <div className="mt-1.5 flex justify-end gap-1">
        <button type="button" className={keyClass} onClick={onCancel} data-lcd-key>
          {t("workspaceNotes.cancel")}
        </button>
        <button
          type="button"
          className={`${keyClass} font-semibold text-[var(--color-text-primary)]`}
          onClick={onSave}
          data-lcd-key
        >
          {t("workspaceNotes.save")}
        </button>
      </div>
    </div>
  );
}

/** A saved note, in the diff or in the list of everything waiting to be sent. */
export function DiffNoteCard({
  note,
  showPath = false,
  stale = false,
  onEdit,
  onDelete,
}: {
  note: DiffNote;
  /** The list names the file; in the diff the file is already on screen. */
  showPath?: boolean;
  /** The noted lines are no longer in the diff being shown. */
  stale?: boolean;
  onEdit?: () => void;
  onDelete: () => void;
}) {
  const { t } = useTranslation("chat");
  return (
    <div className="workspace-diff-note" data-diff-note={note.id}>
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          {showPath ? (
            <div className="truncate font-mono text-xs text-[var(--color-text-secondary)]">
              {note.path}:{diffNoteRange(note)}
              {stale ? ` · ${t("workspaceNotes.stale")}` : ""}
            </div>
          ) : null}
          <p className="whitespace-pre-wrap break-words font-sans text-sm text-[var(--color-text-primary)]">
            {note.text}
          </p>
        </div>
        <div className="flex shrink-0 gap-1">
          {onEdit ? (
            <button type="button" className={keyClass} onClick={onEdit} data-lcd-key>
              {t("workspaceNotes.edit")}
            </button>
          ) : null}
          <button type="button" className={keyClass} onClick={onDelete} data-lcd-key>
            {t("workspaceNotes.delete")}
          </button>
        </div>
      </div>
    </div>
  );
}
