import { useTranslation } from "react-i18next";
import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type Dispatch,
  type ReactNode,
  type RefObject,
  type SetStateAction,
  type TextareaHTMLAttributes,
} from "react";
import type { Task, TaskChecklistItem, TaskWaitingOn } from "../../../types";
import { formatFullTime, formatTime } from "../../../utils/time";
import { classNames } from "../../../utils/classNames";
import {
  type TaskAttemptVerdict,
  type TaskTypeDefinition,
  type TaskWorkflowCoverage,
  type TaskTypeId,
} from "../../../utils/taskWorkflow";
import { SelectCombobox } from "../../SelectCombobox";
import { CloseIcon, PlusIcon } from "../../Icons";
import { Button } from "../../ui/button";
import {
  alignTaskDraftTaskType,
  getWaitingOnOptions,
  nextChecklistItemId,
  priorityLabel,
  taskIsLive,
  taskOptionLabel,
  taskWithDescendants,
  type ContextTranslator,
  type TaskDeleteInfo,
  type TaskDraft,
  type TaskStale,
} from "../model";
import type { ContextModalUi } from "../ui";
import { TaskSubtaskList } from "./TaskSubtaskList";
import { useActorName } from "../actorNames";
import { pressOnSaveShortcut } from "../../../utils/saveShortcut";

/**
 * Select values for a field that can be empty. An item needs a value, and the
 * field's own text, which can be any text, is kept apart from "none" by a prefix.
 */
const NONE = "none";
const asOption = (value: string) => (value ? `=${value}` : NONE);
const fromOption = (option: string) => (option.startsWith("=") ? option.slice(1) : "");
const PRIORITIES = ["low", "normal", "high", "urgent"];

/** The task's place in the backlog, and what the drawer offers there. */
export type TaskBacklogLink = {
  /**
   * The entry the task came from: its title in the current backlog file, "" while that is not
   * known yet, or null when the file does not have it. Undefined for a task from no entry.
   */
  sourceTitle?: string | null;
  onShowSource?: () => void;
  /** Take the task's result to its entry. */
  onUpdateSource?: () => void;
  onPutBack?: () => void;
};

interface TaskEditorPanelProps {
  tr: ContextTranslator;
  ui: ContextModalUi;
  taskEditorMode: "none" | "create" | "edit";
  taskDraft: TaskDraft | null;
  openingItem?: TaskChecklistItem;
  hasTaskUnsaved: boolean;
  /** A save is under way: the draft is what is being saved, so it holds still. */
  syncBusy: boolean;
  error: string;
  /** The task was deleted while it was open. */
  taskGone: boolean;
  taskStale: TaskStale;
  /** Goes up each time a save was refused: the notice saying why is then brought into view. */
  refusals?: number;
  selectedTask: Task | null;
  subtasks: readonly Task[];
  assigneeChoices: readonly string[];
  parentChoices: readonly Task[];
  selectedTaskDeleteInfo: TaskDeleteInfo;
  selectedTaskDeleteHint: string;
  taskWorkflowCoverage: TaskWorkflowCoverage;
  taskTypeId: TaskTypeId;
  selectedTaskType: TaskTypeDefinition;
  titleRef?: RefObject<HTMLTextAreaElement | null>;
  closeLabel?: string;
  setTaskDraft: Dispatch<SetStateAction<TaskDraft | null>>;
  onTaskTypeChange: (value: TaskTypeId) => void;
  /** Drop the edits: a new task starts over, an existing one loads its latest version. */
  onResetTask: () => void;
  onClose: () => void;
  /** Shows the task's messages in the chat; absent for a task not yet created. */
  onViewConversation?: () => void;
  onDeleteSelectedTask: () => void;
  onSaveTask: () => void;
  onOpenTask: (taskId: string) => void;
  onAddSubtask: () => void;
  backlogLink?: TaskBacklogLink | null;
}

/** The choices for an actor field: none, the given ones, and a value no longer among them. */
function actorItems(
  none: string,
  choices: readonly string[],
  value: string,
  name: (id: string) => string,
) {
  const ids = [...new Set([...choices, value].filter(Boolean))];
  return [
    { value: NONE, label: none },
    ...ids.map((id) => ({ value: asOption(id), label: name(id) })),
  ];
}

export function TaskEditorPanel({
  tr,
  ui,
  taskEditorMode,
  taskDraft,
  openingItem,
  hasTaskUnsaved,
  syncBusy,
  error,
  taskGone,
  taskStale,
  refusals = 0,
  selectedTask,
  subtasks,
  assigneeChoices,
  parentChoices,
  selectedTaskDeleteInfo,
  selectedTaskDeleteHint,
  taskWorkflowCoverage,
  taskTypeId,
  selectedTaskType,
  titleRef,
  closeLabel,
  setTaskDraft,
  onTaskTypeChange,
  onResetTask,
  onClose,
  onViewConversation,
  onDeleteSelectedTask,
  onSaveTask,
  onOpenTask,
  onAddSubtask,
  backlogLink,
}: TaskEditorPanelProps) {
  const { i18n } = useTranslation("modals");
  const actorName = useActorName();
  // The notice sits at the top of a form that is usually scrolled when Save is pressed.
  useEffect(() => {
    if (!refusals) return;
    document.querySelector("[data-task-editor-alert]")?.scrollIntoView?.({ block: "center" });
  }, [refusals]);
  // The panel mounts for each opening. Editing or refreshing must not move the field.
  const [outcomeFirst] = useState(
    () => taskEditorMode === "edit" && !!taskDraft?.outcome.trim() && !taskIsLive(taskDraft),
  );
  useLayoutEffect(() => {
    if (taskEditorMode === "create") titleRef?.current?.focus({ preventScroll: true });
  }, [taskEditorMode, titleRef]);
  if (taskEditorMode === "none" || !taskDraft) {
    return null;
  }

  const isCreate = taskEditorMode === "create";
  const locked = syncBusy;
  const update = (patch: Partial<TaskDraft>) =>
    setTaskDraft((prev) => (prev ? { ...prev, ...patch } : prev));
  const labelClass = classNames(
    "mb-1 block text-xs font-medium uppercase tracking-wide",
    ui.mutedTextClass,
  );
  const field = (label: string, control: ReactNode, note?: ReactNode) => (
    <label className="block min-w-0 text-sm">
      <span className={labelClass}>{label}</span>
      {control}
      {note}
    </label>
  );

  const priorityValues = [
    ...PRIORITIES,
    ...(taskDraft.priority && !PRIORITIES.includes(taskDraft.priority) ? [taskDraft.priority] : []),
  ];
  // A task cannot go under itself or under one of its own subtasks.
  const underSelf = taskWithDescendants(selectedTask?.id || "", parentChoices);
  const parentItems = [
    { value: NONE, label: tr("context.rootTask", "Root task") },
    ...parentChoices
      .filter((task) => !underSelf.has(task.id))
      .map((task) => ({ value: asOption(task.id), label: taskOptionLabel(task) })),
    ...(taskDraft.parentId && !parentChoices.some((task) => task.id === taskDraft.parentId)
      ? [{ value: asOption(taskDraft.parentId), label: taskDraft.parentId }]
      : []),
  ];
  const heading = isCreate
    ? taskDraft.parentId
      ? tr("context.newSubtask", "New subtask of {{id}}", { id: taskDraft.parentId })
      : tr("context.newTask", "New task")
    : selectedTask?.id || tr("context.taskDetails", "Task editor");
  const isDone = String(taskDraft.status || "").toLowerCase() === "done";
  const statusChoices = [
    { value: "planned", label: tr("context.planned", "Planned") },
    { value: "active", label: tr("context.active", "Active") },
    { value: "done", label: tr("context.done", "Done") },
    { value: "archived", label: tr("context.archived", "Archived") },
  ];
  const availableStatusChoices =
    taskDraft.status && !statusChoices.some((item) => item.value === taskDraft.status)
      ? [...statusChoices, { value: taskDraft.status, label: taskDraft.status }]
      : statusChoices;
  const outcomeField = field(
    tr("context.outcome", "Outcome"),
    <GrowingTextarea
      value={taskDraft.outcome}
      readOnly={locked}
      onChange={(event) => update({ outcome: event.target.value })}
      placeholder={tr("context.outcomePlaceholder", "The result, in a sentence or two")}
      className={classNames(ui.textareaClass, "min-h-[72px]")}
    />,
    isDone && !taskDraft.outcome.trim() ? (
      <span className={classNames("mt-1 block text-xs", ui.mutedTextClass)}>
        {tr("context.outcomeDoneHint", "Add a short result so others can see what was done.")}
      </span>
    ) : null,
  );
  // Explain a new hand-off before the user saves it. Compare with the draft's
  // base, which is what saving writes against, so a change made elsewhere
  // while the user edits another field does not raise it.
  const handoffUnsaved =
    !taskGone && !!taskDraft.handoffTo && taskDraft.handoffTo !== taskDraft.base.fields.handoffTo;
  const handoffField = field(
    tr("context.handoffField", "Hand off to"),
    <SelectCombobox
      items={actorItems(
        tr("context.none", "None"),
        assigneeChoices,
        taskDraft.handoffTo,
        actorName,
      )}
      value={asOption(taskDraft.handoffTo)}
      onChange={(value) => update({ handoffTo: fromOption(value) })}
      ariaLabel={tr("context.handoffField", "Hand off to")}
      className={ui.inputClass}
      disabled={locked}
      searchable
    />,
    handoffUnsaved ? (
      <span className={classNames("mt-1 block text-xs", ui.mutedTextClass)}>
        {tr(
          "context.handoffHint",
          "After you save, they can edit the task. Handing off doesn't automatically send a message or change the assignee.",
        )}
      </span>
    ) : null,
  );
  // A wait on the user reaches Waiting for you only with the messages a member listed; the
  // Web cannot list them, so a new task or one without them says it stays on the board.
  const unlistedWait =
    taskDraft.waitingOn === "user" &&
    (taskDraft.status === "planned" || taskDraft.status === "active") &&
    !(taskEditorMode === "edit" && selectedTask?.user_instructions?.length);
  // The board only records the owner; an agent hears about it in chat.
  const assigneeUnsaved =
    !taskGone && !!taskDraft.assignee && taskDraft.assignee !== taskDraft.base.fields.assignee;
  const blockedField = field(
    tr("context.blockedBy", "Blocked by"),
    <textarea
      value={taskDraft.blockedBy}
      readOnly={locked}
      onChange={(event) => update({ blockedBy: event.target.value })}
      className={classNames(ui.textareaClass, "min-h-[72px]")}
      placeholder={tr("context.blockedByPlaceholder", "Task IDs, one per line")}
    />,
  );
  const taskTimes =
    !isCreate && selectedTask ? (
      <p className={classNames("text-xs", ui.mutedTextClass)}>
        {[
          selectedTask.created_at
            ? `${tr("context.createdAt", "Created")} ${formatFullTime(selectedTask.created_at)}`
            : "",
          selectedTask.updated_at
            ? tr("context.updated", "Updated {{time}}", {
                time: formatTime(selectedTask.updated_at, i18n?.language),
              })
            : "",
          selectedTask.archived_from
            ? `${tr("context.archivedFrom", "Archived from")} ${selectedTask.archived_from}`
            : "",
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
    ) : null;

  return (
    <section
      data-task-editor=""
      className="flex h-full min-h-0 flex-col"
      aria-busy={syncBusy}
      onKeyDownCapture={pressOnSaveShortcut("[data-task-save]")}
    >
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-4 py-3 sm:px-5">
        <div className="flex min-w-0 items-center gap-2">
          <h2 className="shrink-0 truncate text-sm font-semibold text-[var(--color-text-primary)]">
            {heading}
          </h2>
          {hasTaskUnsaved ? (
            <span
              data-task-unsaved=""
              className="shrink-0 rounded-full bg-amber-500/15 px-2 py-0.5 text-[11px] font-medium text-amber-600 dark:text-amber-400"
            >
              {tr("context.unsaved", "Unsaved")}
            </span>
          ) : null}
        </div>
        <div className="ml-auto flex min-w-0 max-w-full flex-wrap items-center gap-2">
          {onViewConversation ? (
            <button
              type="button"
              onClick={onViewConversation}
              className={classNames(
                ui.buttonSecondaryClass,
                "max-sm:min-h-9 max-sm:px-2.5 max-sm:py-1.5 max-sm:text-xs",
              )}
              data-task-view-conversation=""
            >
              {tr("context.viewTaskConversation", "View conversation")}
            </button>
          ) : null}
          <button
            type="button"
            onClick={onClose}
            className={classNames(
              ui.buttonSecondaryClass,
              "max-sm:min-h-9 max-sm:px-2.5 max-sm:py-1.5 max-sm:text-xs",
            )}
          >
            {closeLabel ?? tr("context.close", "Close")}
          </button>
        </div>
      </div>

      <div
        data-task-editor-scroll
        className="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain px-4 py-4 sm:px-5"
      >
        {error ? (
          <div
            role="alert"
            data-task-editor-alert=""
            className="rounded-xl border border-rose-500/30 bg-rose-500/15 px-3 py-2 text-sm text-rose-600 dark:text-rose-400"
          >
            {error}
          </div>
        ) : null}
        {taskGone ? (
          <div
            role="alert"
            data-task-editor-alert=""
            className="rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-sm text-amber-700 dark:text-amber-300"
          >
            {tr(
              "context.taskGone",
              "This task no longer exists, so your edits can't be saved here. Copy anything you want to keep.",
            )}
          </div>
        ) : taskStale ? (
          <div
            role="alert"
            data-task-editor-alert=""
            className="space-y-2 rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-sm text-amber-700 dark:text-amber-300"
          >
            <p>
              {taskStale === "unconfirmed"
                ? tr(
                    "context.taskReadbackFailed",
                    "Saved, but the latest version could not be loaded. Reload it before editing again.",
                  )
                : tr(
                    "context.taskChangedElsewhere",
                    "This task has changed since you opened it. Saving now could overwrite those changes, so it is refused. Copy anything you want to keep, then reload the latest version.",
                  )}
            </p>
            <button
              type="button"
              onClick={onResetTask}
              disabled={syncBusy}
              className={ui.buttonSecondaryClass}
            >
              {tr("context.reloadLatest", "Reload latest version")}
            </button>
          </div>
        ) : null}

        {!isCreate && backlogLink && backlogLink.sourceTitle !== undefined ? (
          <div
            data-task-backlog-source=""
            className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-sm"
          >
            {backlogLink.sourceTitle === null ? (
              <span className={ui.mutedTextClass}>
                {tr(
                  "context.taskSourceMissing",
                  "This task came from a backlog entry that is not in the current backlog file.",
                )}
              </span>
            ) : (
              <>
                <span className={ui.mutedTextClass}>
                  {tr("context.taskFromBacklog", "From the backlog:")}
                </span>
                {backlogLink.sourceTitle && backlogLink.onShowSource ? (
                  <button
                    type="button"
                    onClick={backlogLink.onShowSource}
                    className="min-w-0 break-words text-left text-[var(--color-text-primary)] underline decoration-[var(--glass-border-subtle)] underline-offset-2 hover:decoration-current focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                  >
                    {backlogLink.sourceTitle}
                  </button>
                ) : (
                  <span className={ui.mutedTextClass}>…</span>
                )}
              </>
            )}
            {backlogLink.onUpdateSource ? (
              <button
                type="button"
                onClick={backlogLink.onUpdateSource}
                disabled={syncBusy || hasTaskUnsaved}
                title={
                  hasTaskUnsaved
                    ? tr("context.saveTaskFirst", "Save or discard your changes first.")
                    : undefined
                }
                className={ui.buttonSecondaryClass}
              >
                {tr("context.taskUpdateSource", "Update the entry…")}
              </button>
            ) : null}
          </div>
        ) : null}

        {field(
          tr("context.titleField", "Title"),
          <GrowingTextarea
            ref={(element) => {
              if (titleRef) titleRef.current = element;
            }}
            rows={1}
            value={taskDraft.title}
            readOnly={locked}
            onChange={(event) => update({ title: event.target.value.replace(/[\r\n]+/g, " ") })}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || event.keyCode === 229) return;
              if (event.key === "Enter") event.preventDefault();
            }}
            className={classNames(ui.inputClass, "text-base font-semibold")}
          />,
        )}

        <div className="grid gap-3 sm:grid-cols-2">
          <div className="min-w-0 sm:col-span-2">
            <span className={labelClass}>{tr("context.status", "Status")}</span>
            <div
              role="group"
              aria-label={tr("context.status", "Status")}
              data-task-editor-status=""
            >
              {availableStatusChoices.map((item) => (
                <button
                  key={item.value}
                  type="button"
                  aria-pressed={taskDraft.status === item.value}
                  disabled={locked}
                  onClick={() => update({ status: item.value })}
                >
                  {item.label}
                </button>
              ))}
            </div>
          </div>
          {outcomeFirst ? <div className="min-w-0 sm:col-span-2">{outcomeField}</div> : null}
          {field(
            tr("context.assignee", "Assignee"),
            <SelectCombobox
              items={actorItems(
                tr("context.unassigned", "Unassigned"),
                assigneeChoices,
                taskDraft.assignee,
                actorName,
              )}
              value={asOption(taskDraft.assignee)}
              onChange={(value) => update({ assignee: fromOption(value) })}
              ariaLabel={tr("context.assignee", "Assignee")}
              className={ui.inputClass}
              disabled={locked}
              searchable
            />,
            assigneeUnsaved ? (
              <span className={classNames("mt-1 block text-xs", ui.mutedTextClass)}>
                {tr(
                  "context.assigneeHint",
                  "Saving doesn't tell them. To have them start now, tell them in chat.",
                )}
              </span>
            ) : null,
          )}
          {field(
            tr("context.priority", "Priority"),
            <SelectCombobox
              items={[
                { value: NONE, label: tr("context.noPriority", "No priority") },
                ...priorityValues.map((value) => ({
                  value: asOption(value),
                  label: priorityLabel(value, tr),
                })),
              ]}
              value={asOption(taskDraft.priority)}
              onChange={(value) => update({ priority: fromOption(value) })}
              ariaLabel={tr("context.priority", "Priority")}
              className={ui.inputClass}
              disabled={locked}
            />,
          )}
          {field(
            tr("context.waitingOn", "Waiting on"),
            <SelectCombobox
              items={getWaitingOnOptions(tr)}
              value={taskDraft.waitingOn}
              onChange={(value) => update({ waitingOn: value as TaskWaitingOn })}
              ariaLabel={tr("context.waitingOn", "Waiting on")}
              className={ui.inputClass}
              disabled={locked}
            />,
            unlistedWait ? (
              <span
                data-task-unlisted=""
                className={classNames("mt-1 block text-xs", ui.mutedTextClass)}
              >
                {tr(
                  "context.noUserInstructionsHint",
                  "Not under Waiting for you: no instructions listed",
                )}
              </span>
            ) : null,
          )}
          {handoffField}
          <div data-task-editor-blocked="" className="min-w-0 sm:col-span-2">
            {blockedField}
          </div>
        </div>

        {outcomeFirst ? null : outcomeField}

        <ChecklistEditor
          tr={tr}
          ui={ui}
          items={taskDraft.checklist}
          openingItem={taskEditorMode === "edit" ? openingItem : undefined}
          locked={locked}
          onChange={(checklist) => update({ checklist })}
        />

        {field(
          tr("context.notes", "Notes"),
          <GrowingTextarea
            value={taskDraft.notes}
            readOnly={locked}
            onChange={(event) => update({ notes: event.target.value })}
            className={classNames(ui.textareaClass, "min-h-[180px]")}
          />,
        )}

        {isCreate ? null : (
          <TaskSubtaskList
            tr={tr}
            ui={ui}
            subtasks={subtasks}
            onOpenTask={onOpenTask}
            onAddSubtask={taskGone ? undefined : onAddSubtask}
          />
        )}

        <details className="rounded-xl border border-[var(--glass-border-subtle)] px-3 py-3">
          <summary className="cursor-pointer text-sm font-medium text-[var(--color-text-primary)]">
            {tr("context.advancedTaskFields", "Advanced details")}
          </summary>
          <div className="mt-3 space-y-3">
            <div className="grid gap-3 sm:grid-cols-2">
              {field(
                tr("context.parentTask", "Parent task"),
                <SelectCombobox
                  items={parentItems}
                  value={asOption(taskDraft.parentId)}
                  onChange={(value) => {
                    const parentId = fromOption(value);
                    setTaskDraft((prev) =>
                      prev
                        ? {
                            ...prev,
                            parentId,
                            taskType: alignTaskDraftTaskType(
                              prev.taskType,
                              parentId,
                              prev.parentId,
                            ),
                          }
                        : prev,
                    );
                  }}
                  ariaLabel={tr("context.parentTask", "Parent task")}
                  className={ui.inputClass}
                  disabled={locked}
                  searchable
                />,
              )}
            </div>
            <TaskTypeSection
              tr={tr}
              ui={ui}
              taskDraft={taskDraft}
              taskTypeId={taskTypeId}
              selectedTaskType={selectedTaskType}
              taskWorkflowCoverage={taskWorkflowCoverage}
              locked={locked}
              onTaskTypeChange={onTaskTypeChange}
            />
            {taskTimes}
          </div>
        </details>

        {/* Why Delete is not offered: read when looked for, not kept on screen. */}
        {!isCreate && selectedTask && selectedTaskDeleteHint ? (
          <p className={classNames("text-xs", ui.mutedTextClass)}>{selectedTaskDeleteHint}</p>
        ) : null}
      </div>

      <div className="shrink-0 border-t border-[var(--glass-border-subtle)] px-4 pt-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] sm:px-5">
        <div className="flex flex-wrap items-center gap-2">
          {!isCreate && selectedTask && selectedTaskDeleteInfo.allowed ? (
            <button
              type="button"
              onClick={onDeleteSelectedTask}
              disabled={syncBusy}
              className={ui.buttonDangerClass}
            >
              {tr("context.deleteTask", "Delete")}
            </button>
          ) : null}
          {!isCreate && selectedTask && backlogLink?.onPutBack ? (
            <button
              type="button"
              onClick={backlogLink.onPutBack}
              disabled={syncBusy || hasTaskUnsaved}
              title={
                hasTaskUnsaved
                  ? tr("context.saveTaskFirst", "Save or discard your changes first.")
                  : undefined
              }
              className={ui.buttonSecondaryClass}
            >
              {tr("context.taskPutBack", "Put back in the backlog")}
            </button>
          ) : null}
          <div className="ml-auto flex flex-wrap items-center gap-2">
            {hasTaskUnsaved && !taskGone ? (
              <button
                type="button"
                onClick={onResetTask}
                disabled={syncBusy}
                className={ui.buttonSecondaryClass}
              >
                {isCreate
                  ? tr("context.clear", "Clear")
                  : tr("context.discardChanges", "Discard changes")}
              </button>
            ) : null}
            <button
              type="button"
              onClick={onSaveTask}
              disabled={
                syncBusy ||
                taskGone ||
                taskStale === "unconfirmed" ||
                (!isCreate && !hasTaskUnsaved)
              }
              className={ui.buttonPrimaryClass}
              title={tr("context.saveShortcutHint", "Ctrl / ⌘ + Enter to save")}
              data-task-save
            >
              <span>
                {syncBusy
                  ? tr("context.saving", "Saving…")
                  : isCreate
                    ? tr("context.createTask", "Create task")
                    : tr("context.saveTask", "Save task")}
              </span>
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}

// Many screens tall. Past it the box scrolls inside, so huge text cannot push
// the controls below it beyond the browser's height limit.
const MAX_GROWN_HEIGHT_PX = 10_000;

/** As tall as its text, so a long record scrolls with the editor instead of inside a box. */
function GrowingTextarea({
  className,
  ref: outer,
  ...props
}: TextareaHTMLAttributes<HTMLTextAreaElement> & {
  ref?: (element: HTMLTextAreaElement | null) => void;
}) {
  const ref = useRef<HTMLTextAreaElement | null>(null);
  const fit = useCallback(() => {
    const node = ref.current;
    if (!node) return;
    // Measuring collapses the box for a moment, which can pull the editor's scroll back.
    const scroller = node.closest<HTMLElement>("[data-task-editor-scroll]");
    const top = scroller?.scrollTop ?? 0;
    // Measure without a scrollbar, which would narrow the text and overstate its height.
    node.style.overflowY = "hidden";
    node.style.height = "auto";
    const height = node.scrollHeight + node.offsetHeight - node.clientHeight;
    node.style.height = `${Math.min(height, MAX_GROWN_HEIGHT_PX)}px`;
    if (height > MAX_GROWN_HEIGHT_PX) node.style.overflowY = "auto";
    if (scroller) scroller.scrollTop = top;
  }, []);
  useLayoutEffect(fit, [fit, props.value]);
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    // Text wraps again when the editor's width changes.
    let width = node.clientWidth;
    const observer = new ResizeObserver(() => {
      if (node.clientWidth === width) return;
      width = node.clientWidth;
      fit();
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [fit]);
  return (
    <textarea
      ref={(element) => {
        ref.current = element;
        outer?.(element);
      }}
      {...props}
      className={className}
      // Inline, so no resize class in `className` can let the box be dragged over its text.
      style={{ ...props.style, resize: "none" }}
    />
  );
}

function ChecklistEditor({
  openingItem,
  tr,
  ui,
  items,
  locked,
  onChange,
}: {
  tr: ContextTranslator;
  ui: ContextModalUi;
  items: TaskChecklistItem[];
  openingItem?: TaskChecklistItem;
  locked: boolean;
  onChange: (items: TaskChecklistItem[]) => void;
}) {
  // Freeze the completed IDs on collapse so a new check can be undone in place.
  const [folded, setFolded] = useState<Set<string> | null>(null);
  const listed = items.filter((item) => item.text.trim());
  const done = listed.filter((item) => item.status === "done");
  const hidden = new Set(done.filter((item) => folded?.has(item.id)).map((item) => item.id));
  if (hidden.size === items.length) hidden.clear();

  const inputs = useRef(new Map<string, HTMLTextAreaElement>());
  const openingInput = useRef<HTMLTextAreaElement | null>(null);
  // Measure after the textareas have grown. Leave the keyboard focus and the board alone.
  useLayoutEffect(() => {
    const node = openingInput.current;
    const scroller = node?.closest<HTMLElement>("[data-task-editor-scroll]");
    if (!node || !scroller) return;
    if (scroller.querySelector("[data-task-editor-alert]")) return;
    const row = node.getBoundingClientRect();
    const box = scroller.getBoundingClientRect();
    if (row.top >= box.top && row.bottom <= box.bottom) return;
    scroller.scrollTop += row.top - box.top - Math.max(0, (box.height - row.height) / 2);
  }, []);

  const addButton = useRef<HTMLButtonElement>(null);
  const focusId = useRef<string | null>(null);
  const statusId = useId();
  useEffect(() => {
    if (focusId.current === null) return;
    (inputs.current.get(focusId.current) ?? addButton.current)?.focus();
    focusId.current = null;
  });
  const add = (after = items.length - 1) => {
    const id = nextChecklistItemId(items);
    focusId.current = id;
    onChange([
      ...items.slice(0, after + 1),
      { id, text: "", status: "pending" },
      ...items.slice(after + 1),
    ]);
  };
  const change = (index: number, patch: Partial<TaskChecklistItem>) =>
    onChange(items.map((item, at) => (at === index ? { ...item, ...patch } : item)));
  const remove = (index: number) => {
    const visible = items.filter((item) => !hidden.has(item.id));
    const at = visible.indexOf(items[index]);
    focusId.current = (visible[at - 1] ?? visible[at + 1])?.id ?? "";
    if (visible.length === 1) setFolded(null);
    onChange(items.filter((_, at) => at !== index));
  };

  return (
    <fieldset className="min-w-0">
      <legend className="mb-1 flex w-full flex-wrap items-center gap-2">
        <span
          className={classNames(
            "mr-auto text-xs font-medium uppercase tracking-wide",
            ui.mutedTextClass,
          )}
        >
          {tr("context.checklist", "Checklist")}
        </span>
        {listed.length > 0 ? (
          <span className={classNames("text-xs", ui.mutedTextClass)}>
            {tr("context.checklistDone", "{{done}} of {{total}} done", {
              done: done.length,
              total: listed.length,
            })}
          </span>
        ) : null}
        {hidden.size > 0 || (done.length > 0 && done.length < listed.length) ? (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="px-1 underline underline-offset-2"
            onClick={() => setFolded(hidden.size ? null : new Set(done.map((item) => item.id)))}
          >
            {hidden.size
              ? tr("context.checklistShowAll", "Show all ({{hidden}} hidden)", {
                  hidden: hidden.size,
                })
              : tr("context.checklistHideDone", "Hide completed")}
          </Button>
        ) : null}
      </legend>
      {items.length > 0 ? (
        <ul className="space-y-1.5">
          {items.map((item, index) => {
            if (hidden.has(item.id)) return null;
            // Compare draft text, since a textarea normalizes line endings.
            const quoted = item.id === openingItem?.id && item.text === openingItem.text;
            const label = tr("context.checklistItem", "Checklist item {{n}}", { n: index + 1 });
            // A status the checkbox cannot show is shown as written beside it.
            const other =
              item.status && !["pending", "in_progress", "done"].includes(item.status)
                ? String(item.status)
                : "";
            return (
              <li key={`${item.id}:${index}`} className="flex items-start gap-1">
                <label
                  className="flex size-10 shrink-0 cursor-pointer items-center justify-center"
                  title={
                    item.status === "in_progress"
                      ? tr("context.checklistInProgress", "In progress")
                      : undefined
                  }
                >
                  <input
                    type="checkbox"
                    className="size-4 cursor-pointer accent-[var(--color-text-primary)]"
                    checked={item.status === "done"}
                    ref={(element) => {
                      if (element) element.indeterminate = item.status === "in_progress";
                    }}
                    disabled={locked}
                    onChange={() =>
                      change(index, { status: item.status === "done" ? "pending" : "done" })
                    }
                    aria-label={tr("context.checklistItemDone", "Done: {{item}}", {
                      item: item.text.trim() || label,
                    })}
                    aria-describedby={other ? `${statusId}-${index}` : undefined}
                  />
                </label>
                <GrowingTextarea
                  ref={(element) => {
                    if (quoted) openingInput.current = element;
                    if (element) inputs.current.set(item.id, element);
                    else inputs.current.delete(item.id);
                  }}
                  rows={1}
                  style={quoted ? { backgroundColor: "var(--glass-bg-active)" } : undefined}
                  value={item.text}
                  readOnly={locked}
                  aria-label={label}
                  onChange={(event) => change(index, { text: event.target.value })}
                  onKeyDown={(event) => {
                    // Enter that ends an IME composition only commits the text. While a save
                    // is on its way the rows are held like their text.
                    if (locked || event.nativeEvent.isComposing || event.keyCode === 229) return;
                    if (event.key === "Enter") {
                      event.preventDefault();
                      if (item.text.trim()) add(index);
                    } else if (event.key === "Backspace" && !item.text) {
                      event.preventDefault();
                      remove(index);
                    }
                  }}
                  className={classNames(
                    ui.inputClass,
                    "min-h-10 min-w-0 flex-1 px-3 py-2",
                    item.status === "done" && "text-[var(--color-text-muted)] line-through",
                  )}
                />
                {other ? (
                  <span
                    id={`${statusId}-${index}`}
                    title={other}
                    className="max-w-[6rem] shrink-0 truncate rounded-full border border-[var(--glass-border-subtle)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)]"
                  >
                    {other}
                  </span>
                ) : null}
                <button
                  type="button"
                  disabled={locked}
                  onClick={() => remove(index)}
                  aria-label={tr("context.checklistRemove", "Remove item {{n}}", { n: index + 1 })}
                  className="flex size-10 shrink-0 items-center justify-center rounded-lg text-[var(--color-text-muted)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] disabled:opacity-50"
                >
                  <CloseIcon
                    size={24}
                    strokeWidth={2}
                    absoluteStrokeWidth={false}
                    className="size-4"
                    aria-hidden="true"
                  />
                </button>
              </li>
            );
          })}
        </ul>
      ) : null}
      <button
        ref={addButton}
        type="button"
        disabled={locked}
        onClick={() => add()}
        className={classNames(ui.buttonSecondaryClass, "mt-2 gap-1.5")}
      >
        <PlusIcon
          size={24}
          strokeWidth={2}
          absoluteStrokeWidth={false}
          className="size-4"
          aria-hidden="true"
        />
        {tr("context.checklistAdd", "Add item")}
      </button>
    </fieldset>
  );
}

/**
 * The task type and what it asks of a task's notes. These describe how
 * complete a record is; they never decide whether it can move or finish.
 */
function TaskTypeSection({
  tr,
  ui,
  taskDraft,
  taskTypeId,
  selectedTaskType,
  taskWorkflowCoverage,
  locked,
  onTaskTypeChange,
}: {
  tr: ContextTranslator;
  ui: ContextModalUi;
  taskDraft: TaskDraft;
  taskTypeId: TaskTypeId;
  selectedTaskType: TaskTypeDefinition;
  taskWorkflowCoverage: TaskWorkflowCoverage;
  locked: boolean;
  onTaskTypeChange: (value: TaskTypeId) => void;
}) {
  const attemptToneClass = (verdict: TaskAttemptVerdict) =>
    classNames(
      "rounded-full px-2 py-0.5 text-[11px] font-medium",
      verdict === "keep"
        ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400"
        : verdict === "discard"
          ? "bg-amber-500/15 text-amber-600 dark:text-amber-400"
          : verdict === "crash"
            ? "bg-rose-500/15 text-rose-600 dark:text-rose-400"
            : "glass-panel text-[var(--color-text-secondary)]",
    );
  const presentClass = (ok: boolean) =>
    classNames(
      "rounded-full px-2 py-0.5 text-[11px] font-medium",
      ok
        ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400"
        : "glass-panel text-[var(--color-text-secondary)]",
    );
  const latestAttemptLabel =
    taskWorkflowCoverage.latestAttemptVerdict === "keep"
      ? tr("context.latestAttemptKeep", "Latest keep")
      : taskWorkflowCoverage.latestAttemptVerdict === "discard"
        ? tr("context.latestAttemptDiscard", "Latest discard")
        : taskWorkflowCoverage.latestAttemptVerdict === "crash"
          ? tr("context.latestAttemptCrash", "Latest crash")
          : taskWorkflowCoverage.latestAttemptVerdict === "continue"
            ? tr("context.latestAttemptContinue", "Latest continue")
            : "";
  const taskTypeDescription =
    selectedTaskType.id === "free"
      ? tr(
          "context.taskTypeDescFree",
          "Keep it lightweight. Use this when extra structure would add more ceremony than control.",
        )
      : selectedTaskType.id === "standard"
        ? tr(
            "context.taskTypeDescStandard",
            "Use the normal closed-loop contract: goal, evidence, owner, and closeout.",
          )
        : tr(
            "context.taskTypeDescOptimization",
            "For metric-sensitive work. Capture baseline, metric, verifier boundary, current best, and next frontier.",
          );
  const structured =
    taskWorkflowCoverage.taskTypeFamily === "standard" || taskWorkflowCoverage.isOptimization;
  const isDone = String(taskDraft.status || "").toLowerCase() === "done";

  return (
    <div className="space-y-2 border-t border-[var(--glass-border-subtle)] pt-3">
      <label className="block text-sm">
        <span
          className={classNames(
            "mb-1 block text-xs font-medium uppercase tracking-wide",
            ui.mutedTextClass,
          )}
        >
          {tr("context.taskWorkflow", "Task type")}
        </span>
        <SelectCombobox
          items={[
            { value: "free", label: tr("context.taskTypeFree", "Free") },
            { value: "standard", label: tr("context.taskTypeStandard", "Standard") },
            { value: "optimization", label: tr("context.taskTypeOptimization", "Optimization") },
          ]}
          value={taskTypeId}
          onChange={(value) => onTaskTypeChange(value as TaskTypeId)}
          ariaLabel={tr("context.taskType", "Task type")}
          className={ui.inputClass}
          disabled={locked}
        />
      </label>
      <p className={classNames("text-xs", ui.mutedTextClass)}>{taskTypeDescription}</p>
      {structured ? (
        <div className="flex flex-wrap gap-1.5">
          <span
            className={presentClass(taskWorkflowCoverage.hasGoal)}
            data-task-coverage={taskWorkflowCoverage.hasGoal ? "present" : "missing"}
          >
            {tr("context.goal", "Goal")}
          </span>
          <span
            className={presentClass(taskWorkflowCoverage.hasSuccessCriteria)}
            data-task-coverage={taskWorkflowCoverage.hasSuccessCriteria ? "present" : "missing"}
          >
            {tr("context.successCriteria", "Success criteria")}
          </span>
          <span
            className={presentClass(taskWorkflowCoverage.hasRequiredEvidence)}
            data-task-coverage={taskWorkflowCoverage.hasRequiredEvidence ? "present" : "missing"}
          >
            {tr("context.requiredEvidence", "Required evidence")}
          </span>
          {taskWorkflowCoverage.taskTypeFamily === "standard" ? (
            <span
              className={presentClass(taskWorkflowCoverage.hasOwner)}
              data-task-coverage={taskWorkflowCoverage.hasOwner ? "present" : "missing"}
            >
              {tr("context.owner", "Owner")}
            </span>
          ) : null}
          {taskWorkflowCoverage.isOptimization ? (
            <>
              <span
                className={presentClass(taskWorkflowCoverage.hasBaseline)}
                data-task-coverage={taskWorkflowCoverage.hasBaseline ? "present" : "missing"}
              >
                {tr("context.baseline", "Baseline")}
              </span>
              <span
                className={presentClass(taskWorkflowCoverage.hasPrimaryMetric)}
                data-task-coverage={taskWorkflowCoverage.hasPrimaryMetric ? "present" : "missing"}
              >
                {tr("context.primaryMetric", "Primary metric")}
              </span>
              <span
                className={presentClass(taskWorkflowCoverage.hasVerifierBoundary)}
                data-task-coverage={
                  taskWorkflowCoverage.hasVerifierBoundary ? "present" : "missing"
                }
              >
                {tr("context.verifierBoundary", "Verifier boundary")}
              </span>
              <span
                className={presentClass(taskWorkflowCoverage.hasCurrentBest)}
                data-task-coverage={taskWorkflowCoverage.hasCurrentBest ? "present" : "missing"}
              >
                {tr("context.currentBest", "Current best")}
              </span>
              <span
                className={presentClass(taskWorkflowCoverage.hasFrontierNext)}
                data-task-coverage={taskWorkflowCoverage.hasFrontierNext ? "present" : "missing"}
              >
                {tr("context.frontierNext", "Frontier next")}
              </span>
            </>
          ) : null}
          {isDone ? (
            <>
              <span
                className={presentClass(taskWorkflowCoverage.hasCloseoutVerdict)}
                data-task-coverage={taskWorkflowCoverage.hasCloseoutVerdict ? "present" : "missing"}
              >
                {tr("context.closeoutVerdict", "Closeout verdict")}
              </span>
              <span
                className={presentClass(taskWorkflowCoverage.hasVerificationSummary)}
                data-task-coverage={
                  taskWorkflowCoverage.hasVerificationSummary ? "present" : "missing"
                }
              >
                {tr("context.verificationSummary", "Verification summary")}
              </span>
              {taskWorkflowCoverage.isOptimization ? (
                <span
                  className={presentClass(taskWorkflowCoverage.hasAttemptDecision)}
                  data-task-coverage={
                    taskWorkflowCoverage.hasAttemptDecision ? "present" : "missing"
                  }
                >
                  {tr("context.attemptDecision", "Attempt decision")}
                </span>
              ) : null}
            </>
          ) : null}
        </div>
      ) : null}
      {taskWorkflowCoverage.isOptimization &&
      (taskWorkflowCoverage.hasCurrentBest ||
        taskWorkflowCoverage.hasFrontierNext ||
        taskWorkflowCoverage.hasAttemptLog) ? (
        <div className="grid gap-2 text-xs">
          {taskWorkflowCoverage.hasCurrentBest ? (
            <div>
              <div className={classNames("font-medium", ui.mutedTextClass)}>
                {tr("context.currentBest", "Current best")}
              </div>
              <div className="mt-1 text-[var(--color-text-primary)]">
                {taskWorkflowCoverage.currentBestSummary}
              </div>
            </div>
          ) : null}
          {taskWorkflowCoverage.hasFrontierNext ? (
            <div>
              <div className={classNames("font-medium", ui.mutedTextClass)}>
                {tr("context.frontierNext", "Frontier next")}
              </div>
              <div className="mt-1 text-[var(--color-text-primary)]">
                {taskWorkflowCoverage.frontierNextSummary}
              </div>
            </div>
          ) : null}
          {taskWorkflowCoverage.hasAttemptLog ? (
            <div className="flex flex-wrap items-center gap-2">
              {latestAttemptLabel ? (
                <span
                  className={attemptToneClass(taskWorkflowCoverage.latestAttemptVerdict)}
                  data-task-attempt={taskWorkflowCoverage.latestAttemptVerdict}
                >
                  {latestAttemptLabel}
                </span>
              ) : null}
              <span className={classNames("min-w-0 flex-1", ui.subtleTextClass)}>
                {taskWorkflowCoverage.latestAttemptSummary ||
                  tr("context.attemptLogPresent", "Attempt log recorded")}
              </span>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
