import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { sendMessage } from "../../services/api";
import { useGroupStore } from "../../stores/useGroupStore";
import { DiffNoteCard } from "./DiffNoteWidgets";
import { formatDiffNotesMessage, sortDiffNotes, type DiffNote } from "./diffNotesModel";
import { diffNotesScope, useDiffNotesStore } from "./diffNotesStore";

const NO_NOTES: DiffNote[] = [];

/**
 * Everything noted in this workspace, across files, and the one action on it: send all of it
 * as a single message to an agent. The notes are cleared only once the message is accepted.
 */
export function DiffNotesBar({
  groupId,
  scopeKey,
  staleIds,
}: {
  groupId: string;
  scopeKey: string;
  /** Notes of the file on screen that its diff no longer contains. */
  staleIds: readonly string[];
}) {
  const { t } = useTranslation("chat");
  const scope = diffNotesScope(groupId, scopeKey);
  const notes = useDiffNotesStore((state) => state.notes[scope] ?? NO_NOTES);
  const remembered = useDiffNotesStore((state) => state.recipients[groupId] ?? "");
  const setRecipient = useDiffNotesStore((state) => state.setRecipient);
  const remove = useDiffNotesStore((state) => state.remove);
  const clear = useDiffNotesStore((state) => state.clear);
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  const groupActors = useGroupStore((state) => state.actors);
  // The store holds the open Group's members; another Group's workspace offers nobody.
  const actors = useMemo(
    () =>
      selectedGroupId === groupId ? groupActors.filter((actor) => actor.enabled !== false) : [],
    [groupActors, groupId, selectedGroupId],
  );
  const [open, setOpen] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const [sentTo, setSentTo] = useState("");

  const recipient = actors.some((actor) => actor.id === remembered)
    ? remembered
    : (actors[0]?.id ?? "");
  const ordered = useMemo(() => sortDiffNotes(notes), [notes]);

  const send = async () => {
    if (!recipient || sending || !notes.length) return;
    setSending(true);
    setError("");
    const text = formatDiffNotesMessage(notes, {
      heading: (count) => t("workspaceNotes.messageHeading", { count }),
      staged: t("workspaceNotes.messageStaged"),
      removed: (line) => t("workspaceNotes.messageRemoved", { line }),
      more: (count) => t("workspaceNotes.messageMore", { count }),
      cut: (count) => t("workspaceNotes.messageCut", { count }),
    });
    const response = await sendMessage(groupId, text, [recipient]);
    setSending(false);
    if (!response.ok) {
      setError(response.error?.message || t("workspaceNotes.sendFailed"));
      return;
    }
    const actor = actors.find((item) => item.id === recipient);
    setSentTo(actor?.title || recipient);
    setOpen(false);
    clear(scope);
  };

  if (!notes.length) {
    return sentTo ? (
      <p
        role="status"
        className="shrink-0 border-t border-[var(--glass-border-subtle)] px-3 py-2 text-xs text-[var(--color-text-secondary)]"
      >
        {t("workspaceNotes.sent", { name: sentTo })}
      </p>
    ) : null;
  }

  return (
    <div
      className="shrink-0 border-t border-[var(--glass-border-subtle)] text-xs"
      data-diff-notes-bar
      data-diff-notes-count={notes.length}
    >
      {open ? (
        <div className="max-h-[40vh] space-y-2 overflow-auto px-3 pt-2">
          {ordered.map((note) => (
            <DiffNoteCard
              key={note.id}
              note={note}
              showPath
              stale={staleIds.includes(note.id)}
              onDelete={() => remove(scope, note.id)}
            />
          ))}
        </div>
      ) : null}
      <div className="flex flex-wrap items-center gap-2 px-3 py-2">
        <button
          type="button"
          aria-expanded={open}
          className="rounded px-2 py-1 font-semibold text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg)]"
          onClick={() => setOpen((value) => !value)}
          data-lcd-key
        >
          {t("workspaceNotes.count", { count: notes.length })}
        </button>
        {error ? (
          <span role="alert" className="min-w-0 break-words text-rose-600" data-status-tone="error">
            {error}
          </span>
        ) : null}
        <span className="ml-auto flex min-w-0 flex-wrap items-center gap-2">
          {actors.length ? (
            <select
              aria-label={t("workspaceNotes.recipient")}
              className="glass-input max-w-[12rem] rounded-lg px-2 py-1"
              value={recipient}
              disabled={sending}
              onChange={(event) => setRecipient(groupId, event.target.value)}
            >
              {actors.map((actor) => (
                <option key={actor.id} value={actor.id}>
                  {actor.title || actor.id}
                </option>
              ))}
            </select>
          ) : (
            <span className="text-[var(--color-text-secondary)]">
              {t("workspaceNotes.noRecipient")}
            </span>
          )}
          <button
            type="button"
            className="glass-btn rounded-lg px-3 py-1.5 font-semibold text-[var(--color-text-primary)] disabled:opacity-40"
            disabled={!recipient || sending}
            onClick={() => void send()}
            data-lcd-key
          >
            {t(sending ? "workspaceNotes.sending" : "workspaceNotes.send")}
          </button>
        </span>
      </div>
    </div>
  );
}
