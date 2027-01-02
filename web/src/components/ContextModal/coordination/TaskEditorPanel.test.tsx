// @vitest-environment happy-dom
import { act, useState, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { Task } from "../../../types";
import { evaluateTaskWorkflow, getTaskTypeDefinition } from "../../../utils/taskWorkflow";
import { emptyTaskDraft, taskToDraft, type TaskDraft } from "../model";
import { createContextModalUi } from "../ui";
import { TaskEditorPanel } from "./TaskEditorPanel";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const tr = (_key: string, fallback: string, options?: Record<string, unknown>) =>
  fallback.replace(/\{\{(\w+)\}\}/g, (_match, name: string) => String(options?.[name] ?? ""));

const task: Task = {
  id: "T7",
  title: "Ship notifications",
  status: "active",
  rev: 4,
  checklist: [
    { id: "item-1", text: "Write the sender", status: "done" },
    { id: "item-3", text: "Test on iPhone", status: "in_progress" },
  ],
};

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let current: TaskDraft | null;
let replaceDraft: (draft: TaskDraft | null) => void;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

type Props = Partial<ComponentProps<typeof TaskEditorPanel>>;

function Editor({ initial = task, ...props }: Props & { initial?: Task }) {
  const [draft, setDraft] = useState<TaskDraft | null>(() => taskToDraft(initial));
  current = draft;
  // The modal rebuilds the draft from the saved task after a save.
  replaceDraft = setDraft;
  return (
    <TaskEditorPanel
      tr={tr}
      ui={createContextModalUi(false)}
      taskEditorMode="edit"
      taskDraft={draft}
      hasTaskUnsaved={false}
      syncBusy={false}
      error=""
      taskGone={false}
      taskStale=""
      selectedTask={task}
      subtasks={[]}
      assigneeChoices={["claude-1", "codex-1"]}
      parentChoices={[]}
      selectedTaskDeleteInfo={{ allowed: false, total: 1, reason: "self_history" }}
      selectedTaskDeleteHint=""
      taskWorkflowCoverage={evaluateTaskWorkflow({ status: draft?.status })}
      taskTypeId="standard"
      selectedTaskType={getTaskTypeDefinition("standard")}
      setTaskDraft={setDraft}
      onTaskTypeChange={vi.fn()}
      onResetTask={vi.fn()}
      onClose={vi.fn()}
      onDeleteSelectedTask={vi.fn()}
      onSaveTask={vi.fn()}
      onOpenTask={vi.fn()}
      onAddSubtask={vi.fn()}
      {...props}
    />
  );
}

function render(props: Props = {}, initial?: Task) {
  act(() => root.render(<Editor {...props} initial={initial} />));
}

function button(label: string): HTMLButtonElement {
  const found = [...host.querySelectorAll("button")].find(
    (item) => item.textContent?.trim() === label || item.getAttribute("aria-label") === label,
  );
  if (!found) throw new Error(`Missing button ${label}`);
  return found;
}

function itemInput(n: number): HTMLTextAreaElement {
  // A text area, so a long item wraps instead of running off the edge.
  const input = host.querySelector<HTMLTextAreaElement>(
    `textarea[aria-label="Checklist item ${n}"]`,
  );
  if (!input) throw new Error(`Missing checklist item ${n}`);
  return input;
}

function type(input: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const prototype =
    input instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(prototype, "value")?.set;
  act(() => {
    setter?.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function outcomePosition() {
  const fields = Array.from(
    host.querySelectorAll("[data-task-editor-status], label, [data-task-editor-blocked]"),
  );
  const outcomes = fields.filter((field) => field.querySelector("span")?.textContent === "Outcome");
  expect(outcomes).toHaveLength(1);
  const outcome = outcomes[0]!;
  const index = fields.indexOf(outcome);
  const status = fields.findIndex((field) => field.hasAttribute("data-task-editor-status"));
  const blocked = fields.findIndex((field) => field.hasAttribute("data-task-editor-blocked"));
  expect(status).toBeGreaterThanOrEqual(0);
  expect(blocked).toBeGreaterThan(status);
  return {
    input: outcome.querySelector("textarea")!,
    afterStatus: index === status + 1,
    afterBlocked: index > blocked,
  };
}

it.each(["done", "archived"])(
  "puts an existing %s outcome after status for the whole visit",
  (status) => {
    const initial = { ...task, status, outcome: "Verified" };
    render({ selectedTask: initial }, initial);
    const { input, afterStatus } = outcomePosition();
    expect(afterStatus).toBe(true);
    input.focus();
    type(input, "");
    expect(current?.outcome).toBe("");
    expect(document.activeElement).toBe(input);
    expect(outcomePosition().afterStatus).toBe(true);
    act(() => button("Active").click());
    expect(current?.status).toBe("active");
    const latest = { ...task, rev: 5, outcome: "Reopened" };
    act(() => replaceDraft(taskToDraft(latest)));
    render({ selectedTask: latest });
    expect(outcomePosition().input).toBe(input);
    expect(input.value).toBe("Reopened");
    expect(outcomePosition().afterStatus).toBe(true);

    act(() => root.render(null));
    render({ selectedTask: latest }, latest);
    expect(outcomePosition().afterBlocked).toBe(true);
  },
);

it.each([
  ["edit", "done", "  "],
  ["edit", "archived", ""],
  ["edit", "planned", "Partial result"],
  ["edit", "active", "Partial result"],
  ["create", "done", "New result"],
] as const)("keeps the usual field order for %s / %s with %j", (mode, status, outcome) => {
  const initial = { ...task, status, outcome };
  render({ taskEditorMode: mode, selectedTask: initial }, initial);
  const { input, afterBlocked } = outcomePosition();
  expect(afterBlocked).toBe(true);
  type(input, "Completed");
  act(() => button("Done").click());
  expect(outcomePosition().input).toBe(input);
  expect(outcomePosition().afterBlocked).toBe(true);
});

it("uses a wrapping textarea for the title without allowing newline characters", () => {
  render();
  const label = [...host.querySelectorAll("label")].find(
    (item) => item.querySelector("span")?.textContent === "Title",
  );
  const title = label?.querySelector("textarea");
  expect(title).not.toBeNull();
  expect(label?.querySelector("input")).toBeNull();

  type(title!, "first line\nsecond line");
  expect(current?.title).toBe("first line second line");

  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  title!.dispatchEvent(enter);
  expect(enter.defaultPrevented).toBe(true);
});

it("lets long text grow with the editor rather than be dragged over", () => {
  render();
  const fields = [...host.querySelectorAll("label")]
    .filter((label) =>
      ["Outcome", "Notes"].includes(label.querySelector("span")?.textContent || ""),
    )
    .map((label) => label.querySelector("textarea"));
  // Inline, so the stylesheet order of resize classes cannot bring the handle back.
  for (const field of [...fields, itemInput(1)]) {
    expect(field?.style.resize).toBe("none");
    expect(field?.style.overflowY).toBe("hidden");
  }
  expect(fields).toHaveLength(2);
});

it("lets huge text scroll inside its box so later controls stay within reach", () => {
  render();
  const notes = [...host.querySelectorAll("label")]
    .find((label) => label.querySelector("span")?.textContent === "Notes")
    ?.querySelector("textarea");
  if (!notes) throw new Error("Missing notes");
  let contentHeight = 25_000;
  Object.defineProperty(notes, "scrollHeight", { configurable: true, get: () => contentHeight });
  type(notes, "x".repeat(500_000));
  expect(notes.style.height).toBe("10000px");
  expect(notes.style.overflowY).toBe("auto");

  // Back under the limit, it grows with the editor again.
  contentHeight = 320;
  type(notes, "Short again");
  expect(notes.style.height).toBe("320px");
  expect(notes.style.overflowY).toBe("hidden");
});

it("reveals a quoted draft row once without moving focus or scrolling again on edits", () => {
  const draft = taskToDraft({
    ...task,
    checklist: [
      { id: "repeat", text: "First" },
      { id: "repeat", text: "Target\r\nnext line", status: "done" },
    ],
  });
  const openingItem = draft.checklist[1];
  const bounds = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      const target = this.getAttribute("aria-label") === "Checklist item 2";
      return new DOMRect(0, target ? 950 : 100, 300, target ? 50 : 400);
    });
  try {
    render({ taskDraft: draft, openingItem });
    const scroller = host.querySelector<HTMLElement>("[data-task-editor-scroll]")!;
    expect(scroller.scrollTop).toBe(675);
    expect(document.activeElement).not.toBe(itemInput(2));
    expect(itemInput(2).style.backgroundColor).not.toBe("");
    expect(itemInput(1).style.backgroundColor).toBe("");
    scroller.scrollTop = 10;
    const edited = draft.checklist.map((item) => ({ ...item, text: "Edited" }));
    render({ taskDraft: { ...draft, checklist: edited }, openingItem });
    expect(scroller.scrollTop).toBe(10);
    expect(itemInput(2).style.backgroundColor).toBe("");
  } finally {
    bounds.mockRestore();
  }
});

it("leaves the top visible if the marked item's text has changed or the task is gone", () => {
  const draft = taskToDraft(task);
  const openingItem = draft.checklist[1];
  const bounds = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      return new DOMRect(0, this instanceof HTMLTextAreaElement ? 900 : 0, 300, 400);
    });
  try {
    render({ taskDraft: draft, openingItem: { ...openingItem, text: "Old wording" } });
    const scroller = host.querySelector<HTMLElement>("[data-task-editor-scroll]")!;
    expect(scroller.scrollTop).toBe(0);
    expect(itemInput(2).style.backgroundColor).toBe("");
    act(() => root.render(null));
    render({ taskDraft: draft, openingItem, taskGone: true });
    expect(host.querySelector<HTMLElement>("[data-task-editor-scroll]")!.scrollTop).toBe(0);
  } finally {
    bounds.mockRestore();
  }
});

it("edits the checklist as items that keep their ids", () => {
  render();
  const boxes = host.querySelectorAll<HTMLInputElement>('input[type="checkbox"]');
  expect(boxes[0].checked).toBe(true);
  // In progress shows as neither done nor not done.
  expect(boxes[1].indeterminate).toBe(true);
  expect(host.textContent).toContain("1 of 2 done");

  act(() => button("Add item").click());
  // A new item takes an id no other item has, and has the focus.
  expect(current?.checklist.map((item) => item.id)).toEqual(["item-1", "item-3", "item-4"]);
  expect(document.activeElement).toBe(itemInput(3));
  type(itemInput(3), "Test on Android");

  act(() => boxes[1].click());
  act(() => button("Remove item 1").click());
  expect(current?.checklist).toEqual([
    { id: "item-3", text: "Test on iPhone", status: "done" },
    { id: "item-4", text: "Test on Android", status: "pending" },
  ]);
});

it("folds only completed rows with text and leaves new checks available to undo", () => {
  render(
    {},
    {
      ...task,
      checklist: [
        ...task.checklist!,
        { id: "blank", status: "done", text: " " },
        { id: "legal", status: "blocked", text: "Review" },
        { id: "send", status: "pending", text: "Send" },
      ],
    },
  );
  const initial = current?.checklist;
  act(() => button("Hide completed").click());
  expect(current?.checklist).toBe(initial);
  expect(host.textContent).toContain("1 of 4 done");
  expect(host.querySelectorAll("fieldset li")).toHaveLength(4);
  expect(itemInput(2).value).toBe("Test on iPhone");
  expect(itemInput(3).value).toBe(" ");
  expect(itemInput(4).value).toBe("Review");
  const check = () => host.querySelector<HTMLInputElement>('input[aria-label="Done: Send"]')!;
  const box = check();
  act(() => box.click());
  expect(host.textContent).toContain("2 of 4 done");
  expect(check()).toBe(box);
  act(() => box.click());
  act(() => button("Show all (1 hidden)").click());
  expect(itemInput(1).value).toBe("Write the sender");
  expect(current?.checklist).toEqual(initial);
});

it("edits the complete array by original position and skips folded rows when focusing", () => {
  render(
    {},
    {
      ...task,
      checklist: [
        ...task.checklist!,
        { id: "built", status: "done", text: "Build" },
        { id: "ship", status: "pending", text: "Ship" },
      ],
    },
  );
  act(() => button("Hide completed").click());
  type(itemInput(2), "Test again");
  act(() => {
    itemInput(2).dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  });
  expect(document.activeElement).toBe(itemInput(3));
  type(itemInput(3), "New test");
  expect(current?.checklist.map((item) => item.text)).toEqual([
    "Write the sender",
    "Test again",
    "New test",
    "Build",
    "Ship",
  ]);
  act(() => button("Remove item 3").click());
  expect(document.activeElement).toBe(itemInput(2));
  type(itemInput(4), "");
  act(() => {
    itemInput(4).dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
  });
  expect(document.activeElement).toBe(itemInput(2));
  expect(current?.checklist).toEqual([
    { id: "item-1", status: "done", text: "Write the sender" },
    { id: "item-3", status: "in_progress", text: "Test again" },
    { id: "built", status: "done", text: "Build" },
  ]);
  act(() => button("Remove item 2").click());
  expect(document.activeElement).toBe(button("Add item"));
  expect(host.querySelectorAll("fieldset li")).toHaveLength(2);
  expect(host.querySelector("legend button")).toBeNull();
});

it("does not persist the filter when the editor is reopened, even for the same task", () => {
  render({ syncBusy: true });
  act(() => button("Hide completed").click());
  expect(host.querySelectorAll("fieldset li")).toHaveLength(1);
  expect(itemInput(2).readOnly).toBe(true);
  act(() => root.render(null));
  render();
  expect(host.querySelectorAll("fieldset li")).toHaveLength(2);
  expect(itemInput(1).value).toBe("Write the sender");
});

it("keeps a status it does not show until the item is ticked", () => {
  render(
    {},
    { ...task, checklist: [{ id: "item-1", text: "Waiting on legal", status: "blocked" }] },
  );
  const box = host.querySelector<HTMLInputElement>('input[type="checkbox"]');
  expect(box?.checked).toBe(false);
  // Shown as written beside the item, and read out with its checkbox.
  const shown = document.getElementById(box?.getAttribute("aria-describedby") || "");
  expect(shown?.textContent).toBe("blocked");
  expect(shown?.closest("li")).toBe(box?.closest("li"));
  type(itemInput(1), "Waiting on legal review");
  expect(current?.checklist[0].status).toBe("blocked");
  act(() => box?.click());
  expect(current?.checklist[0].status).toBe("done");
  expect(host.textContent).not.toContain("blocked");
});

it("tells a field's own text from no value, whatever the text", async () => {
  render({}, { ...task, priority: "__none__", assignee: "none" });
  const trigger = (label: string) =>
    host.querySelector<HTMLButtonElement>(`button[role="combobox"][aria-label="${label}"]`)!;
  const option = (text: string) =>
    [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (item) => item.textContent === text,
    )!;
  // A list hands focus back to its field on a task after it has closed; until
  // then that focus would close a list opened in between, which no person is
  // fast enough to do.
  const choose = async (field: string, text: string) => {
    await act(async () => trigger(field).click());
    await act(async () => option(text).click());
    await act(() => new Promise((settle) => setTimeout(settle, 0)));
  };
  expect(trigger("Priority").textContent).toBe("__none__");
  expect(trigger("Assignee").textContent).toBe("none");

  // Choosing the value itself keeps it; choosing none clears it.
  await choose("Priority", "__none__");
  expect(current?.priority).toBe("__none__");
  await choose("Priority", "No priority");
  expect(current?.priority).toBe("");
  await choose("Assignee", "Unassigned");
  expect(current?.assignee).toBe("");
});

it("adds an item on Enter, but not on the Enter that ends an IME composition", () => {
  render();
  const input = itemInput(2);
  act(() => {
    input.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true, isComposing: true }),
    );
  });
  expect(current?.checklist).toHaveLength(2);
  act(() => {
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  });
  expect(current?.checklist).toHaveLength(3);
  expect(document.activeElement).toBe(itemInput(3));
});

it("saves on Ctrl+Enter from a checklist item without also adding a row", () => {
  const onSaveTask = vi.fn();
  const press = (init: KeyboardEventInit) =>
    act(() => {
      itemInput(2).dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
      );
    });
  render({ hasTaskUnsaved: true, onSaveTask });
  press({ ctrlKey: true });
  press({ metaKey: true });
  expect(onSaveTask).toHaveBeenCalledTimes(2);
  expect(current?.checklist).toHaveLength(2);
  expect(button("Save task").title).toBe("Ctrl / ⌘ + Enter to save");

  // Nothing to save, saving, or an input method still composing: the key saves nothing.
  press({ ctrlKey: true, isComposing: true });
  render({ hasTaskUnsaved: false, onSaveTask });
  press({ ctrlKey: true });
  render({ hasTaskUnsaved: true, syncBusy: true, onSaveTask });
  press({ ctrlKey: true });
  expect(onSaveTask).toHaveBeenCalledTimes(2);
  expect(current?.checklist).toHaveLength(2);

  // While saving, the item's own Enter and Backspace change no rows either.
  press({});
  expect(current?.checklist).toHaveLength(2);
  render({ hasTaskUnsaved: true, onSaveTask });
  press({});
  expect(current?.checklist).toHaveLength(3);
});

it("saves only an edit, and never a task deleted elsewhere", () => {
  render();
  expect(button("Save task").disabled).toBe(true);
  render({ hasTaskUnsaved: true });
  expect(button("Save task").disabled).toBe(false);
  expect(button("Discard changes")).toBeDefined();

  render({ hasTaskUnsaved: true, taskGone: true });
  expect(button("Save task").disabled).toBe(true);
  expect(host.querySelector('[role="alert"]')?.textContent).toContain("no longer exists");
});

it("edits status as a draft without saving it immediately", () => {
  const onSaveTask = vi.fn();
  render({ onSaveTask });
  const status = host.querySelector<HTMLElement>("[data-task-editor-status]")!;
  const done = [...status.querySelectorAll("button")].find((item) => item.textContent === "Done")!;
  expect(status.querySelector('[aria-pressed="true"]')?.textContent).toBe("Active");
  act(() => done.click());
  expect(current?.status).toBe("done");
  expect(done.getAttribute("aria-pressed")).toBe("true");
  expect(onSaveTask).not.toHaveBeenCalled();
  render({ onSaveTask, syncBusy: true });
  expect([...status.querySelectorAll("button")].every((item) => item.disabled)).toBe(true);
});

it("keeps field drafts and focus on a parent rerender while advanced details are open", async () => {
  render({}, { ...task, handoff_to: "claude-1", blocked_by: ["T3"] });
  const details = host.querySelector("details")!;
  const findBlocked = () =>
    host.querySelector<HTMLTextAreaElement>('textarea[placeholder="Task IDs, one per line"]')!;
  expect(details.contains(findBlocked())).toBe(false);
  type(findBlocked(), "T3\nT9");
  const handoff = host.querySelector<HTMLButtonElement>(
    'button[role="combobox"][aria-label="Hand off to"]',
  )!;
  await act(async () => handoff.click());
  const option = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
    (item) => item.textContent === "codex-1",
  )!;
  await act(async () => option.click());
  expect(current?.handoffTo).toBe("codex-1");
  expect(current?.blockedBy).toBe("T3\nT9");

  const title = host.querySelector<HTMLInputElement>("input")!;
  title.focus();
  const scroll = host.querySelector<HTMLElement>("[data-task-editor-scroll]")!;
  scroll.scrollTop = 123;
  act(() => {
    details.open = true;
    details.dispatchEvent(new Event("toggle"));
  });
  render({ error: "A later update" }, { ...task, handoff_to: "claude-1", blocked_by: ["T3"] });
  expect(host.querySelector('[role="alert"]')?.textContent).toContain("A later update");
  expect(details.open).toBe(true);
  expect(details.contains(findBlocked())).toBe(false);
  expect(findBlocked().value).toBe("T3\nT9");
  expect(host.querySelector('button[role="combobox"][aria-label="Hand off to"]')?.textContent).toBe(
    "codex-1",
  );
  expect(host.querySelector("input")).toBe(title);
  expect(document.activeElement).toBe(title);
  expect(scroll.scrollTop).toBe(123);
});

it("shows an unfamiliar status without changing the draft", () => {
  render({}, { ...task, status: "reviewing" });
  expect(host.querySelector('[data-task-editor-status] [aria-pressed="true"]')?.textContent).toBe(
    "reviewing",
  );
  expect(current?.status).toBe("reviewing");
});

it("retains the meaning of workflow and subtask states", () => {
  render({
    taskWorkflowCoverage: evaluateTaskWorkflow({ status: "active", assignee: "codex-1" }),
    subtasks: [{ ...task, id: "T8", title: "Subtask", status: "active" }],
  });
  const badges = [...host.querySelectorAll<HTMLElement>("[data-task-coverage]")];
  expect(badges.find((badge) => badge.textContent === "Owner")?.dataset.taskCoverage).toBe(
    "present",
  );
  expect(badges.find((badge) => badge.textContent === "Goal")?.dataset.taskCoverage).toBe(
    "missing",
  );
  expect(host.querySelector("[data-task-subtask-status]")?.textContent).toBe("Active");
  expect(button("Add subtask").querySelector("svg[data-lcd-icon] [data-lcd-glyph]")).not.toBeNull();
});

it("offers Delete only when it can be used, and says why not with the details", () => {
  const hint = "Only tasks that never left Planned can be deleted. Move it to Archived instead.";
  render({ selectedTaskDeleteHint: hint });
  expect([...host.querySelectorAll("button")].some((item) => item.textContent === "Delete")).toBe(
    false,
  );
  // The reason sits with the task's details, not in the footer kept on screen.
  const reason = [...host.querySelectorAll("p")].find((item) => item.textContent === hint);
  expect(reason?.closest(".overflow-y-auto")).not.toBeNull();

  const onDeleteSelectedTask = vi.fn();
  render({ selectedTaskDeleteInfo: { allowed: true, total: 1, reason: "" }, onDeleteSelectedTask });
  act(() => button("Delete").click());
  expect(onDeleteSelectedTask).toHaveBeenCalledOnce();
});

it("shows errors in the drawer and offers the latest version of a stale task", () => {
  const onResetTask = vi.fn();
  render({ error: "Task title is required.", taskStale: "changed", onResetTask });
  const alerts = [...host.querySelectorAll('[role="alert"]')].map((item) => item.textContent);
  expect(alerts[0]).toBe("Task title is required.");
  expect(alerts[1]).toContain("changed since you opened it");
  act(() => button("Reload latest version").click());
  expect(onResetTask).toHaveBeenCalledOnce();
});

it("says a save went through when it could not be read back, and saves again only after a reload", () => {
  render({ taskStale: "unconfirmed", hasTaskUnsaved: true });
  const alert = host.querySelector('[role="alert"]')?.textContent || "";
  expect(alert).toContain("Saved, but");
  expect(alert).not.toContain("changed since");
  expect(button("Save task").disabled).toBe(true);
  expect(button("Reload latest version").disabled).toBe(false);
});

it("holds still while saving", () => {
  render({ syncBusy: true, hasTaskUnsaved: true });
  expect(host.querySelector<HTMLTextAreaElement>("textarea")?.readOnly).toBe(true);
  expect(itemInput(1).readOnly).toBe(true);
  expect(button("Add item").disabled).toBe(true);
  expect(button("Saving…").disabled).toBe(true);
});

it("suggests a result for a finished task without requiring one", () => {
  render({ hasTaskUnsaved: true }, { ...task, status: "done" });
  expect(host.textContent).toContain("Add a short result");
  expect(button("Save task").disabled).toBe(false);
  const outcome = host.querySelector<HTMLTextAreaElement>(
    'textarea[placeholder="The result, in a sentence or two"]',
  );
  if (!outcome) throw new Error("Missing outcome");
  const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set;
  act(() => {
    setter?.call(outcome, "Shipped to all three platforms");
    outcome.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(current?.outcome).toBe("Shipped to all three platforms");
  expect(host.textContent).not.toContain("Add a short result");
});

async function choose(field: string, name: string) {
  await act(async () =>
    host
      .querySelector<HTMLButtonElement>(`button[role="combobox"][aria-label="${field}"]`)!
      .click(),
  );
  const option = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
    (item) => item.textContent === name,
  );
  if (!option) throw new Error(`Missing option ${name} for ${field}`);
  await act(async () => option.click());
}
const chooseHandoff = (name: string) => choose("Hand off to", name);

const handoffHint = "Handing off doesn't automatically send a message";

it("says what a hand-off does only while a new choice is unsaved", async () => {
  const assigned = { ...task, handoff_to: "claude-1" };
  render({ selectedTask: assigned }, assigned);
  expect(host.textContent).not.toContain(handoffHint);
  await chooseHandoff("codex-1");
  expect(current?.handoffTo).toBe("codex-1");
  expect(host.textContent).toContain(handoffHint);
  // Choosing the saved target again leaves nothing to explain.
  await chooseHandoff("claude-1");
  expect(host.textContent).not.toContain(handoffHint);
  await chooseHandoff("codex-1");
  expect(host.textContent).toContain(handoffHint);
  // A task deleted elsewhere cannot be saved.
  render({ selectedTask: assigned, taskGone: true }, assigned);
  expect(host.textContent).not.toContain(handoffHint);
  // After a save the modal rebuilds the draft from the saved task.
  const saved = { ...task, handoff_to: "codex-1", rev: 5 };
  render({ selectedTask: saved }, assigned);
  act(() => replaceDraft(taskToDraft(saved)));
  expect(current?.handoffTo).toBe("codex-1");
  expect(host.textContent).not.toContain(handoffHint);
});

it("does not explain a hand-off that changed elsewhere", () => {
  // The draft keeps the target it was made from; another member changed the task's.
  render({ selectedTask: { ...task, handoff_to: "codex-1" } }, { ...task, handoff_to: "claude-1" });
  expect(current?.handoffTo).toBe("claude-1");
  expect(host.textContent).not.toContain(handoffHint);
});

it("explains a hand-off chosen for a new task, whatever task was open before", async () => {
  render({ taskEditorMode: "create", selectedTask: { ...task, handoff_to: "codex-1" } });
  act(() => replaceDraft(emptyTaskDraft()));
  expect(host.textContent).not.toContain(handoffHint);
  await chooseHandoff("codex-1");
  expect(host.textContent).toContain(handoffHint);
});

it("says that saving a new owner does not tell them", async () => {
  const hint = "Saving doesn't tell them";
  const assigned = { ...task, assignee: "claude-1" };
  render({ selectedTask: assigned }, assigned);
  expect(host.textContent).not.toContain(hint);
  await choose("Assignee", "codex-1");
  expect(current?.assignee).toBe("codex-1");
  expect(host.textContent).toContain(hint);
  await choose("Assignee", "claude-1");
  expect(host.textContent).not.toContain(hint);
  render({ taskEditorMode: "create" });
  act(() => replaceDraft(emptyTaskDraft()));
  expect(host.textContent).not.toContain(hint);
  await choose("Assignee", "codex-1");
  expect(host.textContent).toContain(hint);
});

it("offers the task's conversation for an existing task only", () => {
  const onViewConversation = vi.fn();
  render({ onViewConversation });
  const open = host.querySelector<HTMLButtonElement>("[data-task-view-conversation]")!;
  expect(open.textContent).toBe("View conversation");
  act(() => open.click());
  expect(onViewConversation).toHaveBeenCalledTimes(1);
  // A task being created has no conversation yet, so its editor is given no handler.
  render({ onViewConversation: undefined });
  expect(host.querySelector("[data-task-view-conversation]")).toBeNull();
});

it("says under Waiting on when a wait on the user stays off Waiting for you", () => {
  const hint = (opened: Task) => {
    // A fresh editor each time: the draft is made from the task it opens with.
    act(() => root.unmount());
    root = createRoot(host);
    render({ selectedTask: opened }, opened);
    return host.querySelector("[data-task-unlisted]")?.textContent ?? null;
  };
  const waiting: Task = { ...task, status: "active", waiting_on: "user" };
  expect(hint(waiting)).toBe("Not under Waiting for you: no instructions listed");
  expect(hint({ ...waiting, user_instructions: ["a".repeat(32)] })).toBeNull();
  expect(hint({ ...waiting, status: "done" })).toBeNull();
  expect(hint({ ...waiting, waiting_on: "none" })).toBeNull();
});
