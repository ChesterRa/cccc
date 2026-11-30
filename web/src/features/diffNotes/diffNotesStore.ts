import { create } from "zustand";
import type { DiffNote, DiffNoteLine } from "./diffNotesModel";

export const DIFF_NOTES_STORAGE_KEY = "cccc-diff-notes-v1";
/** More than anyone reviews in one sitting; the oldest make room for the newest. */
const MAX_NOTES_PER_SCOPE = 200;

type Stored = {
  /** Notes waiting to be sent, by workspace. */
  notes: Record<string, DiffNote[]>;
  /** The agent last chosen to receive notes, by Group. */
  recipients: Record<string, string>;
};

type DiffNotesState = Stored & {
  add: (scope: string, note: Omit<DiffNote, "id" | "createdAt">) => void;
  update: (scope: string, id: string, text: string) => void;
  remove: (scope: string, id: string) => void;
  clear: (scope: string) => void;
  setRecipient: (groupId: string, actorId: string) => void;
};

/** Notes belong to one workspace of one Group: the same path elsewhere is another file. */
export function diffNotesScope(groupId: string, scopeKey: string): string {
  return `${groupId}\n${scopeKey}`;
}

const isLine = (value: unknown): value is DiffNoteLine => {
  const line = value as DiffNoteLine | null;
  return (
    !!line &&
    typeof line === "object" &&
    typeof line.key === "string" &&
    ["insert", "delete", "normal"].includes(line.kind) &&
    typeof line.content === "string" &&
    (line.oldLine === null || typeof line.oldLine === "number") &&
    (line.newLine === null || typeof line.newLine === "number")
  );
};

const isNote = (value: unknown): value is DiffNote => {
  const note = value as DiffNote | null;
  return (
    !!note &&
    typeof note === "object" &&
    typeof note.id === "string" &&
    typeof note.path === "string" &&
    (note.side === "worktree" || note.side === "staged") &&
    typeof note.text === "string" &&
    typeof note.createdAt === "number" &&
    Array.isArray(note.lines) &&
    note.lines.length > 0 &&
    note.lines.every(isLine)
  );
};

/** What this browser kept. Anything unreadable is dropped rather than shown half right. */
export function loadDiffNotes(): Stored {
  const empty: Stored = { notes: {}, recipients: {} };
  try {
    const raw = JSON.parse(window.localStorage.getItem(DIFF_NOTES_STORAGE_KEY) || "null") as {
      notes?: unknown;
      recipients?: unknown;
    } | null;
    if (!raw || typeof raw !== "object") return empty;
    const notes: Stored["notes"] = {};
    if (raw.notes && typeof raw.notes === "object" && !Array.isArray(raw.notes)) {
      for (const [scope, list] of Object.entries(raw.notes)) {
        const kept = Array.isArray(list) ? list.filter(isNote) : [];
        if (kept.length) notes[scope] = kept;
      }
    }
    const recipients: Stored["recipients"] = {};
    if (raw.recipients && typeof raw.recipients === "object" && !Array.isArray(raw.recipients)) {
      for (const [groupId, actorId] of Object.entries(raw.recipients)) {
        if (typeof actorId === "string" && actorId) recipients[groupId] = actorId;
      }
    }
    return { notes, recipients };
  } catch {
    return empty;
  }
}

function save({ notes, recipients }: Stored) {
  try {
    window.localStorage.setItem(DIFF_NOTES_STORAGE_KEY, JSON.stringify({ notes, recipients }));
  } catch {
    // Storage that is full or switched off costs the notes a reload, not the session.
  }
}

let sequence = 0;
const newId = () => `${Date.now().toString(36)}-${(sequence++).toString(36)}`;

export const useDiffNotesStore = create<DiffNotesState>((set, get) => {
  const write = (change: Partial<Stored>) => {
    set(change);
    save(get());
  };
  const replace = (scope: string, list: DiffNote[]) => {
    const notes = { ...get().notes };
    if (list.length) notes[scope] = list;
    else delete notes[scope];
    write({ notes });
  };
  return {
    ...(typeof window === "undefined" ? { notes: {}, recipients: {} } : loadDiffNotes()),
    add: (scope, note) => {
      if (!note.text.trim() || !note.lines.length) return;
      const list = [...(get().notes[scope] ?? []), { ...note, id: newId(), createdAt: Date.now() }];
      replace(scope, list.slice(-MAX_NOTES_PER_SCOPE));
    },
    update: (scope, id, text) => {
      if (!text.trim()) return;
      replace(
        scope,
        (get().notes[scope] ?? []).map((note) => (note.id === id ? { ...note, text } : note)),
      );
    },
    remove: (scope, id) =>
      replace(
        scope,
        (get().notes[scope] ?? []).filter((note) => note.id !== id),
      ),
    clear: (scope) => replace(scope, []),
    setRecipient: (groupId, actorId) =>
      write({ recipients: { ...get().recipients, [groupId]: actorId } }),
  };
});
