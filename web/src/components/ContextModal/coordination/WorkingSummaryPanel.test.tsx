// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { constraintEntries } from "../../../features/constraints/entries";
import { createContextModalUi } from "../ui";
import { WorkingSummaryPanel } from "./WorkingSummaryPanel";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const constraintsOf = (constraints: string[]) =>
  constraintEntries({ coordination: { brief: { constraints } } });

let host: HTMLDivElement;
let root: Root;
let props: ComponentProps<typeof WorkingSummaryPanel>;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  props = {
    tr: (key, fallback) => fallback || key,
    ui: createContextModalUi(false),
    groupId: "g_demo",
    readOnly: false,
    loaded: true,
    constraints: constraintsOf(["Preserve runtime history"]),
    brief: {
      objective: "Ship the maintenance release",
      current_focus: "Review the layout",
      project_brief: "Full working summary",
      constraints: ["Preserve runtime history"],
      project_brief_stale: true,
      updated_at: "2026-10-19T04:00:00Z",
    },
    tasksSummary: { active: 2 },
    attentionCounts: { blocked: 1, waitingUser: 1, pendingHandoffs: 0 },
    unassignedCount: 0,
    editingBrief: false,
    briefDraft: {
      objective: "Draft objective",
      currentFocus: "Draft focus",
      projectBrief: "Unsaved summary",
      constraints: "Unsaved constraint",
      projectBriefStale: false,
    },
    briefUnsaved: false,
    syncBusy: false,
    onStartBriefEdit: vi.fn(),
    onCancelBriefEdit: vi.fn(),
    onSaveBrief: vi.fn(),
    onBriefDraftChange: vi.fn(),
  };
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function render() {
  act(() => root.render(<WorkingSummaryPanel {...props} />));
}

function button(label: string) {
  const found = [...host.querySelectorAll("button")].find((el) => el.textContent === label);
  if (!found) throw new Error(`Missing button: ${label}`);
  return found;
}

it("keeps orientation and warnings visible while the summary opens on demand", () => {
  render();
  expect(host.textContent).toContain("Ship the maintenance release");
  expect(host.textContent).toContain("Review the layout");
  // Task counts and filters are presented on the board instead of duplicated here.
  expect(host.textContent).not.toContain("Blocked");
  expect(host.textContent).not.toContain("Waiting user");
  expect(host.textContent).toContain("Project background needs refresh");
  expect(button("Constraints · 1 · Project background").getAttribute("aria-expanded")).toBe(
    "false",
  );
  expect(host.textContent).not.toContain("Full working summary");

  act(() => button("Constraints · 1 · Project background").click());
  // The time is the whole brief's: it closes the brief instead of heading one part of it.
  expect(host.querySelector("[data-goal-edited]")?.textContent).toContain("Last edited");
  expect(host.textContent).not.toContain("Updated");
  expect(button("Constraints · 1 · Project background").getAttribute("aria-expanded")).toBe("true");
  expect(host.textContent).toContain("Full working summary");
  expect(host.textContent).toContain("Preserve runtime history");
  const controlled = button("Constraints · 1 · Project background").getAttribute("aria-controls");
  expect(document.getElementById(controlled!)?.textContent).toContain("Full working summary");
  act(() => button("Constraints · 1 · Project background").click());
  expect(host.textContent).not.toContain("Full working summary");
  expect(props.onSaveBrief).not.toHaveBeenCalled();
});

it("shows and retains the editor even when an external warning opens it", () => {
  render();
  act(() => button("Project background needs refresh").click());
  expect(props.onStartBriefEdit).toHaveBeenCalledOnce();
  props.editingBrief = true;
  render();
  const draft = [...host.querySelectorAll("textarea")].find((el) => el.value === "Unsaved summary");
  expect(draft).toBeDefined();
  // The form holds the objective and focus, so the strip does not repeat the saved ones.
  expect(host.textContent).not.toContain("Ship the maintenance release");
  expect(host.textContent).not.toContain("Review the layout");
  // The form is the brief while editing, so no key offers to fold it.
  expect(host.querySelector("[data-goal-summary-key]")).toBeNull();
  act(() => button("Save").click());
  expect(props.onSaveBrief).toHaveBeenCalledOnce();
  props.editingBrief = false;
  render();
  expect(host.textContent).toContain("Ship the maintenance release");
  expect(host.textContent).toContain("Review the layout");
});

it("marks a missing objective instead of repeating the brief's name", () => {
  props.brief = { ...props.brief!, objective: "" };
  render();
  expect(host.querySelector("[data-goal-objective]")?.textContent).toBe("No objective set");
  expect(host.textContent).toContain("Review the layout");
});

it("names on the closed key what it holds", () => {
  const key = () => host.querySelector("[data-goal-summary-key]")?.textContent;
  render();
  expect(key()).toBe("Constraints · 1 · Project background");
  props.brief = { ...props.brief!, project_brief: "" };
  render();
  expect(key()).toBe("Constraints · 1");
  props.constraints = [];
  render();
  expect(key()).toBe("Constraints");
  props.brief = { ...props.brief!, project_brief: "Full working summary" };
  render();
  expect(key()).toBe("Constraints · Project background");
});

it("offers editing for an empty collapsed summary without becoming navigation", () => {
  props.brief = null;
  props.constraints = [];
  props.tasksSummary = {};
  props.attentionCounts = { blocked: 0, waitingUser: 0, pendingHandoffs: 0 };
  render();
  expect(host.querySelector('[role="tab"]')).toBeNull();
  act(() => button("Edit").click());
  expect(props.onStartBriefEdit).toHaveBeenCalledOnce();
  expect(button("Constraints").getAttribute("aria-expanded")).toBe("true");
  expect(host.textContent).toContain("Add constraints");
  expect(props.onSaveBrief).not.toHaveBeenCalled();
});

it("names the goal and the focus where they are read", () => {
  render();
  const names = [...host.querySelectorAll("[data-goal-lines] dt")].map((el) => el.textContent);
  expect(names).toEqual(["Objective", "Current focus"]);
  props.brief = { ...props.brief!, current_focus: "" };
  render();
  expect(host.querySelectorAll("[data-goal-lines] dt")).toHaveLength(1);
});

it("offers the whole text only while a line is cut, and folds it again", () => {
  const height = vi
    .spyOn(HTMLElement.prototype, "scrollHeight", "get")
    .mockImplementation(function (this: HTMLElement) {
      return this.hasAttribute("data-goal-focus") ? 80 : 0;
    });
  render();
  const lines = host.querySelector("[data-goal-lines]")!;
  act(() => button("Show more").click());
  expect(lines.hasAttribute("data-open")).toBe(true);
  // The constraints stay folded: reading a long line does not open the rest.
  expect(host.querySelector("[data-goal-summary-key]")?.getAttribute("aria-expanded")).toBe(
    "false",
  );
  act(() => button("Constraints · 1 · Project background").click());
  act(() => button("Show less").click());
  expect(lines.hasAttribute("data-open")).toBe(false);
  expect(host.querySelector("[data-goal-summary-key]")?.getAttribute("aria-expanded")).toBe("true");

  // Another editor can shorten the focus while it is expanded.
  act(() => button("Show more").click());
  height.mockRestore();
  props.brief = { ...props.brief!, current_focus: "Today" };
  render();
  expect(host.querySelector("[data-goal-more]")).toBeNull();
  expect(lines.hasAttribute("data-open")).toBe(false);
});

it("edits in the order it reads and folds only an empty background", () => {
  props.editingBrief = true;
  props.brief = { objective: "Open on time", constraints: ["Ask before ordering"] };
  props.constraints = constraintsOf(["Ask before ordering"]);
  props.briefDraft = { ...props.briefDraft, currentFocus: "", projectBrief: "" };
  render();
  const optional = () => host.querySelector("details")!;
  const labels = [...host.querySelectorAll("label > span, details > summary")].map(
    (el) => el.textContent,
  );
  expect(labels).toEqual([
    "Objective",
    "Current focus",
    "Project background (optional)",
    "Constraints",
  ]);
  // The focus is not in the fold: an empty one is offered where a filled one is read. The
  // fold's own line names the one field it holds.
  expect(optional().querySelector("textarea")?.getAttribute("aria-label")).toBe(
    "Project background",
  );
  expect(optional().open).toBe(false);
  expect(host.querySelector('input[type="checkbox"]')).toBeNull();
  expect(host.querySelector("[data-goal-unsaved]")).toBeNull();

  // Text typed before another view was shown is visible on return.
  act(() => root.unmount());
  root = createRoot(host);
  props.briefDraft = { ...props.briefDraft, projectBrief: "The shop opens at nine" };
  props.briefUnsaved = true;
  render();
  expect(optional().open).toBe(true);
  expect(host.querySelector("[data-goal-unsaved]")).not.toBeNull();
});

it("still lets a background marked out of date be cleared", () => {
  props.editingBrief = true;
  props.briefDraft = { ...props.briefDraft, projectBriefStale: true };
  render();
  act(() => host.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click());
  const update = vi.mocked(props.onBriefDraftChange).mock.calls[0][0];
  expect(update(props.briefDraft).projectBriefStale).toBe(false);
});

it("saves the brief on Ctrl+Enter from any of its fields, only while it is being edited", () => {
  const press = (target: Element, init: KeyboardEventInit = { ctrlKey: true }) =>
    act(() => {
      target.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
      );
    });
  render();
  press(button("Edit"));
  expect(props.onSaveBrief).not.toHaveBeenCalled();

  props.editingBrief = true;
  render();
  const fields = [...host.querySelectorAll("textarea")];
  expect(fields.length).toBeGreaterThan(1);
  press(fields[0]!);
  press(fields.at(-1)!, { metaKey: true });
  expect(props.onSaveBrief).toHaveBeenCalledTimes(2);
  expect(button("Save").title).toBe("Ctrl / ⌘ + Enter to save");

  // Plain Enter is a new line; while saving the key does nothing more.
  press(fields[0]!, {});
  props.syncBusy = true;
  render();
  press(host.querySelector("textarea")!);
  expect(props.onSaveBrief).toHaveBeenCalledTimes(2);
});

it("holds every field while a save is on its way, so nothing typed then is dropped", () => {
  props.editingBrief = true;
  render();
  const fields = () => [
    ...host.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>(
      'input:not([type="checkbox"]), textarea',
    ),
  ];
  const stale = () => host.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
  expect(fields()).toHaveLength(4);
  expect(fields().map((field) => field.readOnly)).toEqual([false, false, false, false]);
  expect(stale().disabled).toBe(false);

  props.syncBusy = true;
  render();
  expect(fields().map((field) => field.readOnly)).toEqual([true, true, true, true]);
  expect(stale().disabled).toBe(true);

  // A refused save leaves the form open to go on writing.
  props.syncBusy = false;
  render();
  expect(fields().map((field) => field.readOnly)).toEqual([false, false, false, false]);
});
