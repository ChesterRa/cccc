import { expect, it } from "vite-plus/test";
import type { Task } from "../../types";
import {
  acceptedOwnMove,
  briefChanges,
  briefToDraft,
  directSubtasks,
  draftAfterAcceptedMove,
  draftAfterOwnMove,
  nextChecklistItemId,
  parseLineList,
  parseLines,
  priorityLabel,
  subtaskProgressByParent,
  taskDraftChanged,
  taskStatusLabel,
  taskToDraft,
  taskWithDescendants,
} from "./model";

const task = (id: string, parentId: string | null, status?: Task["status"]): Task => ({
  id,
  title: id,
  parent_id: parentId,
  status,
});

const tasks: Task[] = [
  task("T1", null, "active"),
  task("T2", "T1", "done"),
  task("T10", "T1", "active"),
  task("T3", "T1"),
  task("T4", "T1", "archived"),
  task("T5", "T2", "done"),
  task("T6", "T6", "done"),
];

it("counts direct live subtasks and treats only done as done", () => {
  const progress = subtaskProgressByParent(tasks);
  // T3 has no status (planned), T4 is archived, and grandchild T5 counts for T2.
  expect(progress.get("T1")).toEqual({ done: 1, total: 3 });
  expect(progress.get("T2")).toEqual({ done: 1, total: 1 });
  expect(progress.has("T6")).toBe(false);
  expect(progress.has("T10")).toBe(false);
});

it("lists the same direct subtasks in task-number order", () => {
  expect(directSubtasks("T1", tasks).map((item) => item.id)).toEqual(["T2", "T3", "T10"]);
  expect(directSubtasks("T6", tasks)).toEqual([]);
  expect(directSubtasks("", tasks)).toEqual([]);
});

it("gives a new checklist item an id no item has", () => {
  const items = (...ids: string[]) => ids.map((id) => ({ id, text: id }));
  expect(nextChecklistItemId([])).toBe("item-1");
  expect(nextChecklistItemId(items("item-1", "item-3", "custom"))).toBe("item-4");
  // A number past what is held exactly: the lowest free one, not a loop.
  expect(nextChecklistItemId(items("item-9007199254740992", "item-1"))).toBe("item-2");
  expect(nextChecklistItemId(items("item-9007199254740991", "item-1", "item-2"))).toBe("item-3");
});

it("gives each draft checklist item its own id, the same each time", () => {
  const stored: Task = {
    id: "T1",
    checklist: [
      { id: "", text: "A" },
      { id: "item-1", text: "B" },
      { id: "item-1", text: "C" },
    ],
  };
  const ids = taskToDraft(stored).checklist.map((item) => item.id);
  expect(new Set(ids).size).toBe(3);
  expect(ids[1]).toBe("item-1");
  expect(taskToDraft(stored).checklist.map((item) => item.id)).toEqual(ids);
});

it("translates known priorities while keeping custom values intact", () => {
  const tr = (key: string) => `translated:${key}`;
  expect(priorityLabel(" Medium ", tr)).toBe("translated:context.priorityMedium");
  expect(priorityLabel("night shift", tr)).toBe("night shift");
});

it("labels only its own values, not what every object has", () => {
  const tr = (key: string) => `translated:${key}`;
  for (const value of ["__proto__", "constructor", "toString"]) {
    expect(priorityLabel(value, tr)).toBe(value);
    expect(taskStatusLabel(value, tr)).toBe(value);
  }
  expect(taskStatusLabel("done", tr)).toBe("translated:context.done");
});

it("keeps a comma inside a team rule when the brief is saved", () => {
  const brief = {
    objective: "Ship",
    constraints: ["Commit only when asked, never push", "说中文，时间用 JST"],
  };
  const draft = briefToDraft(brief);
  expect(parseLines(draft.constraints)).toEqual(brief.constraints);
  expect(briefChanges(draft, draft)).toEqual({});
  const added = { ...draft, constraints: `${draft.constraints}\nCash only\n` };
  expect(briefChanges(draft, added)).toEqual({ constraints: [...brief.constraints, "Cash only"] });
  // Task ids may still be separated by commas.
  expect(parseLineList("T1, T2\nT3")).toEqual(["T1", "T2", "T3"]);
});

it("saves the constraints the user left alone exactly as they are stored", () => {
  // Agents can store one over several lines, padded, blank, or the same words twice.
  const stored = [
    "No Chinese in\n  release notes",
    " Ask before paying ",
    " ",
    "Cash only",
    "Cash only ",
  ];
  const draft = briefToDraft({ constraints: stored });
  expect(draft.constraints).toBe(
    "No Chinese in release notes\nAsk before paying\nCash only\nCash only",
  );
  expect(briefChanges(draft, draft, stored)).toEqual({});
  const added = { ...draft, constraints: `${draft.constraints}\nNo force push` };
  expect(briefChanges(draft, added, stored)).toEqual({
    constraints: [stored[0], stored[1], "Cash only", "Cash only ", "No force push"],
  });
  const edited = { ...draft, constraints: "No Chinese in notes\nCash only\nAsk before paying" };
  expect(briefChanges(draft, edited, stored)).toEqual({
    constraints: ["No Chinese in notes", "Cash only", stored[1]],
  });
});

it("carries unsaved edits over a status move the same person made from the board", () => {
  const opened: Task = { id: "T7", title: "Ship", status: "planned", notes: "old", rev: 4 };
  const draft = { ...taskToDraft(opened), notes: "typed while it was planned" };
  const moved: Task = { ...opened, status: "active", rev: 5 };
  const carried = draftAfterOwnMove(moved, draft, "active");
  // The typed text stays, the status follows the move, and saving is fenced on the new version.
  expect(carried?.notes).toBe("typed while it was planned");
  expect(carried?.status).toBe("active");
  expect(carried?.base.rev).toBe(5);
  expect(taskDraftChanged(carried)).toBe(true);
  // A status the person chose in the editor is one of the edits and stays.
  expect(draftAfterOwnMove(moved, { ...draft, status: "done" }, "active")?.status).toBe("done");
  // Someone else wrote as well, or the move did not land: the draft stays refused.
  expect(draftAfterOwnMove({ ...moved, notes: "an agent's" }, draft, "active")).toBeNull();
  expect(draftAfterOwnMove({ ...moved, title: "Renamed" }, draft, "active")).toBeNull();
  expect(draftAfterOwnMove({ ...opened, rev: 5 }, draft, "active")).toBeNull();
});

it("finds a task with everything under it, which cannot be its parent", () => {
  const tree: Task[] = [
    { id: "A", title: "A" },
    { id: "B", title: "B", parent_id: "A" },
    { id: "C", title: "C", parent_id: "B" },
    { id: "D", title: "D" },
    { id: "E", title: "E", parent_id: "D" },
  ];
  expect([...taskWithDescendants("A", tree)].sort()).toEqual(["A", "B", "C"]);
  expect([...taskWithDescendants("C", tree)]).toEqual(["C"]);
  expect(taskWithDescendants("", tree).size).toBe(0);
});

it("carries a draft only over a move the daemon accepted, at the version it reported", () => {
  const opened: Task = { id: "T7", title: "Ship", status: "planned", notes: "old", rev: 4 };
  // The person changed the status in the editor too, then pressed Start on the card.
  const draft = { ...taskToDraft(opened), notes: "typed", status: "done" as const };
  const move = { taskId: "T7", fromRev: 4, to: "active", editor: 3 };
  const accepted = acceptedOwnMove({ task_revisions: { T7: 5 } }, move);
  expect(accepted).toEqual({ ...move, toRev: 5 });
  const mine: Task = { ...opened, status: "active", rev: 5 };
  expect(draftAfterAcceptedMove(accepted, 3, mine, draft)?.base.rev).toBe(5);

  // Refused: someone else had already made it active. The same status on the task is theirs,
  // and saving the draft's "done" over it stays refused.
  expect(acceptedOwnMove(null, move)).toBeNull();
  expect(acceptedOwnMove({ changes: [] }, move)).toBeNull();
  expect(draftAfterAcceptedMove(null, 3, mine, draft)).toBeNull();
  // Accepted, but the task moved on again before it was read back.
  expect(draftAfterAcceptedMove(accepted, 3, { ...mine, rev: 6 }, draft)).toBeNull();
  // Another task was opened in the editor meanwhile, or the draft is of another version.
  expect(draftAfterAcceptedMove(accepted, 4, mine, draft)).toBeNull();
  const later = { ...draft, base: { ...draft.base, rev: 5 } };
  expect(draftAfterAcceptedMove(accepted, 3, mine, later)).toBeNull();
});
