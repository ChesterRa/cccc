import { openTaskConversation } from "../../features/taskView/taskViewStore";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  type DragEndEvent,
  type DragStartEvent,
  KeyboardSensor,
  PointerSensor,
  TouchSensor,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import { useTranslation } from "react-i18next";
import {
  apiJson,
  contextSync,
  deleteCoordinationTaskConfirmed,
  fetchTaskById,
  isTaskRevision,
  moveCoordinationTask,
  restoreCoordinationTask,
  updateCoordinationBrief,
  updateCoordinationTask,
  type ApiResponse,
} from "../../services/api";
import { useGroupStore, useModalStore, useUIStore } from "../../stores";
import { useBacklogSignals } from "../../stores/backlogSignals";
import { SettingsNotice } from "../modals/settings/SettingsKit";
import { UnderlineTabs } from "../ui/underline-tabs";
import { BacklogPanel, type BacklogScopeState } from "./backlog/BacklogPanel";
import {
  backlogFormDirty,
  findEntryById,
  sameSource,
  sourceInFile,
  type BacklogForm,
  type BacklogIntent,
} from "./backlog/backlogModel";
import { loadTasksView, saveTasksView, type TasksView } from "./backlog/taskViewPreference";
import { useBacklog } from "./backlog/useBacklog";
import { reloadContextAfterWrite } from "../../features/contextModal/contextWriteback";
import { useTaskBoardData } from "../../features/contextModal/useTaskBoardData";
import type {
  GroupContext,
  AgentsMdInfo,
  BacklogSource,
  Task,
  TaskChecklistItem,
} from "../../types";
import { evaluateTaskWorkflow, getTaskTypeDefinition } from "../../utils/taskWorkflow";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useScrimEntry } from "../ui/useScrimEntry";
import { useChatObscuringView } from "../../hooks/useChatObscuringView";
import { setWorkspaceDirty } from "../../stores/workspaceNavigation";
import { ModalFrame } from "../modals/ModalFrame";
import { settingsDialogBodyClass, settingsDialogPanelClass } from "../modals/settings/types";
import { AgentsView } from "./agents/AgentsView";
import { AgentsMdPanel } from "./coordination/AgentsMdPanel";
import { constraintEntries } from "../../features/constraints/entries";
import { WorkingSummaryPanel } from "./coordination/WorkingSummaryPanel";
import { TaskBoard } from "./coordination/TaskBoard";
import { TaskDetailLayout } from "./coordination/TaskDetailLayout";
import { TaskEditorPanel, type TaskBacklogLink } from "./coordination/TaskEditorPanel";
import { CapabilitiesTab } from "../modals/settings/CapabilitiesTab";
import {
  briefChanges,
  briefToDraft,
  directSubtasks,
  checklistToSave,
  emptyTaskDraft,
  parseLineList,
  isVisibleContextAgent,
  subtaskProgressByParent,
  acceptedOwnMove,
  draftAfterAcceptedMove,
  type OwnMove,
  taskDraftChanged,
  taskDraftPatch,
  taskHoldsDraftSave,
  taskMatchesDraftBase,
  taskStatus,
  taskToDraft,
  type BoardStatus,
  type BriefDraft,
  type ContextModalView,
  type TaskDraft,
  type TaskDeleteInfo,
  type TaskFilterValue,
  type TaskStale,
} from "./model";
import { createContextModalUi } from "./ui";
import { newClientId } from "../../utils/clientId";
import { ActorNamesContext, actorNameFrom } from "./actorNames";
import { useActorDisplayNameMap } from "../../hooks/useActorDisplayName";

/** Stable while the Group's members are not known yet. */
const NO_ACTORS: readonly { id: string; title?: string }[] = [];

/** Errors that mean the answer to a write was lost, or did not read as an answer. */
const ANSWER_UNCONFIRMED = new Set([
  "NETWORK_ERROR",
  "EMPTY_RESPONSE",
  "HTTP_ERROR",
  "PARSE_ERROR",
  "daemon_unavailable",
  "task_receipt_unconfirmed",
]);

/** Errors for a write refused before it was made. Any other may follow the write. */
const REFUSED_BEFORE_WRITE = new Set([
  "invalid_args",
  "permission_denied",
  "group_not_found",
  "task_not_found",
  "task_conflict",
  "task_changed",
  "version_conflict",
  "task_revision_unavailable",
  "task_delete_check_unavailable",
]);

interface ContextModalProps {
  isOpen: boolean;
  onClose: () => void;
  groupId: string;
  groupTitle?: string;
  context: GroupContext | null;
  initialTaskId?: string | null;
  initialPlace?: "constraints" | "agentsMd" | null;
  onInitialTaskHandled?: () => void;
  onOpenContext: () => Promise<void>;
  onSyncContext: () => Promise<void>;
  /** Shows a message in this Group's conversation. */
  onOpenMessage?: (eventId: string) => void;
  isDark: boolean;
}

export function ContextModal({
  isOpen,
  onClose,
  groupId,
  groupTitle,
  context,
  initialTaskId,
  initialPlace,
  onInitialTaskHandled,
  onOpenContext,
  onSyncContext,
  onOpenMessage,
  isDark,
}: ContextModalProps) {
  const { t } = useTranslation("modals");
  const tr = useCallback(
    (key: string, fallback: string, vars?: Record<string, unknown>) =>
      String(t(key as never, { defaultValue: fallback, ...(vars || {}) } as never)),
    [t],
  );

  const ui = useMemo(() => createContextModalUi(isDark), [isDark]);

  const firstView: ContextModalView = initialPlace === "agentsMd" ? "instructions" : "tasks";
  const [activeView, setActiveView] = useState<ContextModalView>(firstView);
  const navigationId = useId();
  const navigationRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const [taskFilter, setTaskFilter] = useState<TaskFilterValue>("all");
  const [assigneeFilter, setAssigneeFilter] = useState<string>("__all__");
  const [taskQuery, setTaskQuery] = useState("");
  const [dragTaskId, setDragTaskId] = useState("");
  const [archivedExpanded, setArchivedExpanded] = useState(false);
  const [editingBrief, setEditingBrief] = useState(false);
  const [briefDraft, setBriefDraft] = useState<BriefDraft>(briefToDraft(null));
  // What the form showed when editing began.
  const [briefStart, setBriefStart] = useState<BriefDraft>(briefDraft);
  // The constraints it began from, as stored, and their revision: a save must not overwrite
  // what was recorded meanwhile, nor change the ones the user left alone.
  const [startConstraints, setStartConstraints] = useState<{ list?: string[]; rev?: number }>({});
  const [taskEditorMode, setTaskEditorMode] = useState<"none" | "create" | "edit">("none");
  const [selectedTaskId, setSelectedTaskId] = useState("");
  const selectedTaskIdRef = useRef(selectedTaskId);
  selectedTaskIdRef.current = selectedTaskId;
  const [taskDraft, setTaskDraft] = useState<TaskDraft | null>(null);
  const [openingItem, setOpeningItem] = useState<TaskChecklistItem>();
  const taskDraftRef = useRef(taskDraft);
  taskDraftRef.current = taskDraft;
  const taskOpenSeqRef = useRef(0);
  // A save or delete answers only the editing session that made it.
  const editorSessionRef = useRef(0);
  const savingTaskSession = useRef<number | null>(null);
  // The last failed try to create the task open in the drawer, by what it sent.
  const lastCreateRef = useRef<{
    session: number;
    sent: string;
    requestId: string;
    mayExist: boolean;
  } | null>(null);
  // A save or delete was refused because the task changed, or a saved task
  // could not be read back: the draft no longer matches what is stored.
  const [taskStale, setTaskStale] = useState<TaskStale>("");
  // Counts the saves the editor refused, so its notice can be brought into view each time.
  const [taskRefusals, setTaskRefusals] = useState(0);
  // The status move this person made from the board and the daemon accepted, for the draft that
  // was open on that task then: which version it replaced and which it produced.
  const ownMoveRef = useRef<OwnMove | null>(null);
  const taskTitleRef = useRef<HTMLTextAreaElement>(null);
  const [syncBusy, setSyncBusy] = useState(false);
  const [syncError, setSyncError] = useState("");
  const [boardError, setBoardError] = useState("");

  const [agentsMd, setAgentsMd] = useState<AgentsMdInfo | null>(null);
  const [agentsMdBusy, setAgentsMdBusy] = useState(false);
  const [agentsMdError, setAgentsMdError] = useState("");
  const [agentsMdNoScope, setAgentsMdNoScope] = useState(false);
  const [agentsMdNotice, setAgentsMdNotice] = useState("");
  const [editingAgentsMd, setEditingAgentsMd] = useState(false);
  const [agentsMdText, setAgentsMdText] = useState("");
  const [agentsMdExpanded, setAgentsMdExpanded] = useState(false);
  const [notifyAgents, setNotifyAgents] = useState(false);
  const [notifyError, setNotifyError] = useState("");

  const lastOpenedGroupRef = useRef("");
  const modalVisitRef = useRef({ groupId, isOpen });
  const agentsMdReadSeqRef = useRef(0);

  // The backlog belongs to the project folder the Group shows. The read-only public page has
  // none: the daemon refuses it there, so nothing offers it.
  const webReadOnly = useUIStore((state) => state.webReadOnly);
  const groupDocLoaded = useGroupStore((state) => state.groupDoc?.group_id === groupId);
  // The store keeps the selected Group's members beside its document.
  const groupActors = useGroupStore((state) => state.actors);
  const backlogScopeKey = useGroupStore((state) =>
    state.groupDoc?.group_id === groupId ? String(state.groupDoc.active_scope_key || "") : "",
  );
  const backlogScopeUrl = useGroupStore((state) => {
    const doc = state.groupDoc;
    if (doc?.group_id !== groupId || !doc.active_scope_key) return "";
    return String(doc.scopes?.find((scope) => scope.scope_key === doc.active_scope_key)?.url || "");
  });
  const backlogScopeState: BacklogScopeState = !groupDocLoaded
    ? "loading"
    : backlogScopeKey && backlogScopeUrl
      ? "ready"
      : "none";
  const backlogScope = useMemo(
    () =>
      backlogScopeState === "ready" && !webReadOnly
        ? { scopeKey: backlogScopeKey, scopeUrl: backlogScopeUrl }
        : null,
    [backlogScopeKey, backlogScopeState, backlogScopeUrl, webReadOnly],
  );
  const backlog = useBacklog(groupId, backlogScope);
  const backlogRevision = useBacklogSignals((state) => state.revisions[groupId] || 0);
  const [tasksView, setTasksView] = useState<TasksView>("board");
  const [backlogForm, setBacklogForm] = useState<BacklogForm | null>(null);
  const [backlogIntent, setBacklogIntent] = useState<BacklogIntent | null>(null);
  const showingBacklog = !webReadOnly && activeView === "tasks" && tasksView === "backlog";

  const {
    columns: taskColumnPages,
    board,
    taskIndex,
    taskMap,
    tasksSummary,
    facets: taskFacets,
    error: taskLoadError,
    loading: taskLoading,
    matchingCount: taskMatchingCount,
    searchQuery: taskSearchQuery,
    deleteInfoById,
    refresh: refreshTasks,
    loadMore: loadMoreTasks,
    loadTaskDetail,
    forgetTask,
  } = useTaskBoardData({
    groupId,
    isOpen,
    query: taskQuery,
    assignee: assigneeFilter,
    filter: taskFilter,
    includeArchived: archivedExpanded,
    contextTasksVersion: context?.tasks_version,
    selectedTaskId,
  });

  const brief = context?.coordination?.brief || null;
  // Every read names the list's revision; an empty answer, such as a proxy's, does not.
  const briefRead = context?.coordination?.constraints_rev !== undefined;
  const agents = useMemo(
    () =>
      Array.isArray(context?.agent_states)
        ? context.agent_states.filter((agent) => isVisibleContextAgent(agent))
        : [],
    [context],
  );

  const selectedTask = selectedTaskId ? taskMap.get(selectedTaskId) || null : null;
  const taskWorkflowCoverage = useMemo(
    () =>
      evaluateTaskWorkflow({
        parentId: taskDraft?.parentId,
        taskType: taskDraft?.taskType,
        status: taskDraft?.status,
        assignee: taskDraft?.assignee,
        outcome: taskDraft?.outcome,
        notes: taskDraft?.notes,
        checklist: taskDraft?.checklist,
      }),
    [taskDraft],
  );
  const selectedTaskType = useMemo(
    () => getTaskTypeDefinition(taskDraft?.taskType || "standard"),
    [taskDraft?.taskType],
  );

  const attentionCounts = useMemo(
    () => ({
      blocked: taskFacets.blocked,
      waitingUser: taskFacets.waitingUser,
      pendingHandoffs: taskFacets.pendingHandoffs,
    }),
    [taskFacets],
  );

  const agentsMdPathLabel = useMemo(() => {
    const path = String(agentsMd?.path || "").trim();
    return path || "AGENTS.md";
  }, [agentsMd?.path]);
  const notifyMessage = useMemo(
    () =>
      tr(
        "context.agentsMdUpdatedNotify",
        "Repository instructions updated at {{path}}. Re-read this file if it applies to your work.",
        { path: agentsMdPathLabel },
      ),
    [agentsMdPathLabel, tr],
  );

  const assigneeOptions = taskFacets.assignees;
  // Who a task can go to: the Group's members, whether or not they have reported
  // a state, and anyone tasks already name.
  const assigneeChoices = useMemo(
    () =>
      [
        ...new Set([
          ...(groupDocLoaded ? groupActors.map((actor) => String(actor.id || "").trim()) : []),
          ...assigneeOptions,
        ]),
      ]
        .filter((id) => id && id !== "__all__")
        .sort(),
    [assigneeOptions, groupActors, groupDocLoaded],
  );
  // The same names the chat shows; none until the Group's members are known.
  const displayNames = useActorDisplayNameMap(groupDocLoaded ? groupActors : NO_ACTORS);
  const actorName = useMemo(() => actorNameFrom(displayNames), [displayNames]);
  const unassignedCount = taskFacets.unassigned;
  const activeTaskOptions = useMemo(
    () => taskIndex.filter((task) => taskStatus(task) !== "archived"),
    [taskIndex],
  );
  // The index covers every live task regardless of board paging and filters.
  const subtaskProgress = useMemo(() => subtaskProgressByParent(taskIndex), [taskIndex]);
  const selectedSubtasks = useMemo(
    () => directSubtasks(selectedTaskId, taskIndex),
    [selectedTaskId, taskIndex],
  );
  const hasBriefUnsaved = useMemo(
    () => editingBrief && Object.keys(briefChanges(briefStart, briefDraft)).length > 0,
    [briefDraft, briefStart, editingBrief],
  );
  const hasAgentsMdUnsaved = useMemo(
    () => editingAgentsMd && agentsMdText !== String(agentsMd?.content || ""),
    [editingAgentsMd, agentsMd?.content, agentsMdText],
  );
  const hasSteeringUnsaved = hasBriefUnsaved || hasAgentsMdUnsaved;
  const hasTaskUnsaved = taskEditorMode !== "none" && taskDraftChanged(taskDraft);
  const hasBacklogUnsaved = backlogFormDirty(backlogForm);
  // Deleted while it was open: the draft stays, so nothing typed is lost.
  const taskGone = taskEditorMode === "edit" && !!taskDraft && !!selectedTaskId && !selectedTask;
  const taskChangedElsewhere =
    taskEditorMode === "edit" &&
    !!taskDraft &&
    !!selectedTask &&
    !taskMatchesDraftBase(selectedTask, taskDraft);
  const selectedTaskDeleteInfo = useMemo<TaskDeleteInfo>(() => {
    const info = selectedTask ? deleteInfoById[selectedTask.id] : null;
    const reason = info?.reason;
    return {
      allowed: Boolean(info?.allowed),
      total: Number(info?.total || 0),
      reason: reason === "self_history" || reason === "subtree_history" ? reason : "",
    };
  }, [deleteInfoById, selectedTask]);
  const taskEditorVisible = taskEditorMode !== "none" && !!taskDraft;

  const loadAgentsMd = useCallback(
    async (force: boolean = false): Promise<AgentsMdInfo | null> => {
      if (!groupId) return null;
      if (!force && agentsMd !== null) return agentsMd;
      const visit = modalVisitRef.current;
      const seq = ++agentsMdReadSeqRef.current;
      const isCurrent = () => modalVisitRef.current === visit && agentsMdReadSeqRef.current === seq;
      setAgentsMdBusy(true);
      setAgentsMdError("");
      setAgentsMdNoScope(false);
      try {
        const resp = await apiJson<AgentsMdInfo>(
          `/api/v1/groups/${encodeURIComponent(groupId)}/agents_md`,
        );
        if (!isCurrent()) return null;
        if (!resp.ok) {
          setAgentsMd(null);
          if (resp.error?.code === "group_has_no_scope") {
            setAgentsMdNoScope(true);
            return null;
          }
          setAgentsMdError(
            resp.error?.message || tr("context.failedToLoadAgentsMd", "Failed to load AGENTS.md"),
          );
          return null;
        }
        setAgentsMd(resp.result);
        return resp.result ?? null;
      } catch {
        if (isCurrent()) {
          setAgentsMd(null);
          setAgentsMdError(tr("context.failedToLoadAgentsMd", "Failed to load AGENTS.md"));
        }
        return null;
      } finally {
        if (isCurrent()) setAgentsMdBusy(false);
      }
    },
    [groupId, agentsMd, tr],
  );

  useEffect(() => {
    modalVisitRef.current = { groupId, isOpen };
    agentsMdReadSeqRef.current += 1;
    if (!isOpen || !groupId) return;

    setActiveView(firstView);
    setTaskFilter("all");
    setAssigneeFilter("__all__");
    setTaskQuery("");
    setArchivedExpanded(false);
    setDragTaskId("");
    setTaskStale("");
    editorSessionRef.current += 1;
    setTaskEditorMode("none");
    setSelectedTaskId("");
    setTaskDraft(null);
    setSyncBusy(false);
    setSyncError("");
    setBoardError("");
    setEditingBrief(false);
    setAgentsMd(null);
    setAgentsMdBusy(false);
    setAgentsMdError("");
    setAgentsMdNoScope(false);
    setAgentsMdNotice("");
    setEditingAgentsMd(false);
    setAgentsMdText("");
    setAgentsMdExpanded(false);
    setNotifyError("");
    setNotifyAgents(false);
    // The constraints are above the board, not above the backlog.
    setTasksView(initialPlace === "constraints" ? "board" : loadTasksView(groupId));
    setBacklogForm(null);
    setBacklogIntent(null);
    return () => {
      modalVisitRef.current = { groupId, isOpen };
      agentsMdReadSeqRef.current += 1;
    };
  }, [firstView, groupId, initialPlace, isOpen]);

  useEffect(() => {
    if (!isOpen || !groupId) {
      lastOpenedGroupRef.current = "";
      return;
    }
    if (lastOpenedGroupRef.current === groupId) return;
    lastOpenedGroupRef.current = groupId;
    void onOpenContext();
  }, [groupId, isOpen, onOpenContext]);

  // The backlog is read when the modal opens, so a task can name the entry it came from, and
  // again when the backlog view is shown or its file changes while it is. Never on a timer.
  const reloadBacklog = backlog.reload;
  const backlogReadTrigger =
    !isOpen || !backlogScope ? "" : showingBacklog ? `shown:${backlogRevision}` : "hidden";
  useEffect(() => {
    if (backlogReadTrigger) void reloadBacklog();
  }, [backlogReadTrigger, reloadBacklog]);

  const applyContextWriteback = useCallback(
    async <T,>(response: ApiResponse<T>) => reloadContextAfterWrite(response, onSyncContext),
    [onSyncContext],
  );

  // A task as the daemon has it now. A detail read is dropped while the board
  // is behind the task list, so the board catches up first. A reload started
  // meanwhile, like the one the context sync after a task write sets off, takes
  // over from this one and the read is dropped again; one more round then reads
  // against the board it leaves.
  const readTaskNow = useCallback(
    async (taskId: string) => {
      for (let round = 0; round < 2; round += 1) {
        await refreshTasks(taskId);
        const task = await loadTaskDetail(taskId);
        if (task) return task;
      }
      return null;
    },
    [loadTaskDetail, refreshTasks],
  );

  useEffect(() => {
    if (!isOpen || !groupId) return;
    if (
      (activeView === "instructions" || editingAgentsMd) &&
      agentsMd === null &&
      !agentsMdBusy &&
      !agentsMdError &&
      !agentsMdNoScope
    ) {
      void loadAgentsMd();
    }
  }, [
    editingAgentsMd,
    groupId,
    isOpen,
    loadAgentsMd,
    agentsMdBusy,
    agentsMdError,
    agentsMdNoScope,
    agentsMd,
    activeView,
  ]);

  useEffect(() => {
    if (isOpen) {
      if (contentRef.current) contentRef.current.scrollTop = 0;
      navigationRef.current
        ?.querySelector('[aria-selected="true"]')
        ?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    }
  }, [activeView, isOpen]);

  const filteredBoard = board;
  const hasTaskFilters =
    taskFilter !== "all" || assigneeFilter !== "__all__" || taskQuery.trim().length > 0;
  const hiddenArchivedMatches =
    archivedExpanded || hasTaskFilters ? 0 : Number(tasksSummary.archived || 0);
  const visibleTaskTotal = useMemo(
    () =>
      filteredBoard.planned.length +
      filteredBoard.active.length +
      filteredBoard.done.length +
      (archivedExpanded ? filteredBoard.archived.length : 0),
    [archivedExpanded, filteredBoard],
  );
  const hasVisibleTasks = visibleTaskTotal > 0 || taskLoading;
  const archivedToggleCount = hasTaskFilters
    ? taskColumnPages.archived.totalCount
    : Number(tasksSummary.archived || 0);
  const hasArchivedTasks =
    archivedExpanded || archivedToggleCount > 0 || Number(tasksSummary.archived || 0) > 0;

  useEffect(() => {
    if (!isOpen) return;
    if (selectedTask && taskStatus(selectedTask) === "archived") {
      setArchivedExpanded(true);
    }
  }, [isOpen, selectedTask]);

  useEffect(() => {
    if (!isOpen || !selectedTaskId) return;
    void loadTaskDetail(selectedTaskId);
  }, [isOpen, loadTaskDetail, selectedTaskId]);

  useEffect(() => {
    if (taskEditorMode !== "edit") return;
    if (!selectedTaskId) {
      setTaskEditorMode("none");
      if (taskDraft) setTaskDraft(null);
      return;
    }
    if (!selectedTask) {
      // A task deleted while open keeps its draft until the editor is closed.
      if (!taskDraft) {
        setSelectedTaskId("");
        setTaskEditorMode("none");
      }
      return;
    }
    if (!taskDraft) setTaskDraft(taskToDraft(selectedTask));
  }, [selectedTaskId, selectedTask, taskDraft, taskEditorMode]);

  // A draft without edits follows the task as it changes. One with edits
  // stays as it is, and saving it is refused until it is reloaded, unless the
  // task now holds exactly those edits, as after a save whose answer was lost:
  // then they are saved, and the draft is the task again.
  useEffect(() => {
    if (taskEditorMode !== "edit" || !taskDraft || !selectedTask || syncBusy) return;
    if (taskMatchesDraftBase(selectedTask, taskDraft)) return;
    // Only forward: a list read before the last save can arrive after it.
    if ((selectedTask.rev ?? 0) < (taskDraft.base.rev ?? 0)) return;
    if (taskDraftChanged(taskDraft)) {
      const carried = draftAfterAcceptedMove(
        ownMoveRef.current,
        editorSessionRef.current,
        selectedTask,
        taskDraft,
      );
      if (carried) {
        ownMoveRef.current = null;
        setTaskStale("");
        setTaskDraft(carried);
        return;
      }
      if (!isTaskRevision(selectedTask.rev) || !taskHoldsDraftSave(selectedTask, taskDraft)) return;
      setSyncError("");
    } else if (taskStale) {
      return;
    }
    setTaskStale("");
    setTaskDraft(taskToDraft(selectedTask));
  }, [selectedTask, syncBusy, taskDraft, taskEditorMode, taskStale]);

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 8 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 180, tolerance: 6 } }),
    useSensor(KeyboardSensor),
  );

  /** Why a task write was refused, in the user's terms. */
  const taskWriteError = useCallback(
    (error: { code?: string; message?: string } | undefined, fallback: string) =>
      error?.code === "task_revision_unavailable"
        ? tr(
            "context.taskRevisionUnavailable",
            "This task's version could not be read, so nothing was saved. Reload it and try again.",
          )
        : error?.code === "task_delete_check_unavailable"
          ? tr(
              "context.taskDeleteCheckUnavailable",
              "The task's current state could not be read, so nothing was deleted. Check your connection and try again.",
            )
          : ANSWER_UNCONFIRMED.has(String(error?.code || ""))
            ? tr(
                "context.taskWriteUnconfirmed",
                "It could not be confirmed whether this went through. Check the task's current state before trying again.",
              )
            : error?.message || fallback,
    [tr],
  );
  const selectedTaskDeleteHint = useMemo(() => {
    if (!selectedTask || selectedTaskDeleteInfo.allowed || !selectedTaskDeleteInfo.reason)
      return "";
    if (selectedTaskDeleteInfo.reason === "subtree_history") {
      return tr(
        "context.deleteTaskBlockedSubtree",
        "This task has child tasks with execution history, so delete is blocked.",
      );
    }
    return tr(
      "context.deleteTaskBlockedSelf",
      "Only tasks that never left Planned can be deleted. Move it to Archived instead.",
    );
  }, [selectedTask, selectedTaskDeleteInfo, tr]);

  const confirmDiscardTaskChanges = useCallback(() => {
    if (!hasTaskUnsaved || typeof window === "undefined") return true;
    return window.confirm(
      tr("context.unsavedTaskConfirm", "You have unsaved task edits. Discard them and continue?"),
    );
  }, [hasTaskUnsaved, tr]);

  const canSwitchTask = useCallback(
    () => savingTaskSession.current !== editorSessionRef.current && confirmDiscardTaskChanges(),
    [confirmDiscardTaskChanges],
  );

  const showTask = useCallback((task: Task, checklistIndex?: number) => {
    editorSessionRef.current += 1;
    setTaskStale("");
    setSelectedTaskId(task.id);
    const draft = taskToDraft(task);
    // Use the card position only within this snapshot. Draft IDs can be reassigned.
    setOpeningItem(checklistIndex === undefined ? undefined : draft.checklist[checklistIndex]);
    setTaskDraft(draft);
    setTaskEditorMode("edit");
    setSyncError("");
    setBoardError("");
    setActiveView("tasks");
  }, []);

  // A move or a restore from the board is fenced on the revision the board
  // showed: a task changed since is left as it is, and the board is read
  // again instead. What it reports stays on the board, as an editor opened
  // while it ran is about another task.
  const writeFromBoard = useCallback(
    async (
      task: Task,
      write: (groupId: string) => Promise<ApiResponse<unknown>>,
      written?: (result: unknown) => void,
    ) => {
      if (!groupId) return;
      const visit = modalVisitRef.current;
      const isCurrent = () => modalVisitRef.current === visit;
      setSyncBusy(true);
      setBoardError("");
      try {
        const resp = await write(groupId);
        if (!resp.ok) {
          const error = resp.error;
          if (isCurrent()) {
            setBoardError(
              error?.code === "task_conflict"
                ? tr(
                    "context.taskMoveConflict",
                    "{{id}} has changed since the board showed it, so it was not moved. Check its latest state and try again.",
                    { id: task.id },
                  )
                : taskWriteError(
                    error,
                    tr("context.failedToApplyChanges", "Failed to apply changes"),
                  ),
            );
          }
          // What became of the task, whatever became of the write.
          if (isCurrent()) await refreshTasks();
          return;
        }
        // Before the board is read again, so what that read shows can be told from this write.
        if (isCurrent()) written?.(resp.result);
        await applyContextWriteback(resp);
        if (!isCurrent()) return;
        await refreshTasks();
      } finally {
        if (isCurrent()) setSyncBusy(false);
      }
    },
    [applyContextWriteback, groupId, refreshTasks, taskWriteError, tr],
  );

  const moveTaskToStatus = useCallback(
    async (task: Task, nextStatus: BoardStatus) => {
      if (taskStatus(task) === nextStatus) return;
      const fromRev = task.rev;
      const editor = editorSessionRef.current;
      await writeFromBoard(
        task,
        (id) => moveCoordinationTask(id, task.id, nextStatus, fromRev),
        // Only a move the daemon accepted carries a draft over; a refused one leaves it refused.
        (result) => {
          ownMoveRef.current = acceptedOwnMove(result, {
            taskId: task.id,
            fromRev,
            to: nextStatus,
            editor,
          });
        },
      );
    },
    [writeFromBoard],
  );

  // Back to where it was before it was archived, which a move cannot know.
  const restoreTask = useCallback(
    (task: Task) => writeFromBoard(task, (id) => restoreCoordinationTask(id, task.id, task.rev)),
    [writeFromBoard],
  );

  const handleDragStart = useCallback((event: DragStartEvent) => {
    const id = String(event.active.id || "");
    if (id.startsWith("task:")) setDragTaskId(id.slice(5));
  }, []);

  const handleDragEnd = useCallback(
    (event: DragEndEvent) => {
      setDragTaskId("");
      const activeId = String(event.active.id || "");
      if (!activeId.startsWith("task:")) return;
      const boardTasks = Object.values(board).flat();
      const task = boardTasks.find((candidate) => candidate.id === activeId.slice(5));
      if (!task || !event.over) return;
      const overId = String(event.over.id || "");
      let nextStatus: BoardStatus | null = null;
      if (overId.startsWith("column:")) {
        nextStatus = overId.slice(7) as BoardStatus;
      } else if (overId.startsWith("task:")) {
        const overTask = boardTasks.find((candidate) => candidate.id === overId.slice(5));
        if (overTask) nextStatus = taskStatus(overTask) as BoardStatus;
      }
      if (nextStatus && nextStatus !== taskStatus(task)) {
        void moveTaskToStatus(task, nextStatus);
      }
    },
    [board, moveTaskToStatus],
  );

  const selectTask = useCallback(
    (task: Task, checklistIndex?: number) => {
      if (selectedTaskId === task.id && taskEditorMode === "edit") return;
      if (!canSwitchTask()) return;
      showTask(task, checklistIndex);
    },
    [canSwitchTask, selectedTaskId, showTask, taskEditorMode],
  );

  // Read fresh full details before drafting, since cached subtasks may have changed elsewhere.
  // Unsaved edits are confirmed at click time; only the newest click applies, and a later edit,
  // selection or modal visit cancels a pending one instead of being overwritten by it.
  const openSubtask = useCallback(
    (taskId: string) => {
      const request = ++taskOpenSeqRef.current;
      if (!canSwitchTask()) return;
      const visit = modalVisitRef.current;
      const parentId = selectedTaskIdRef.current;
      const draft = taskDraftRef.current;
      void loadTaskDetail(taskId).then((task) => {
        if (
          task &&
          taskOpenSeqRef.current === request &&
          modalVisitRef.current === visit &&
          savingTaskSession.current !== editorSessionRef.current &&
          selectedTaskIdRef.current === parentId &&
          taskDraftRef.current === draft
        ) {
          showTask(task);
        }
      });
    },
    [canSwitchTask, loadTaskDetail, showTask],
  );

  useEffect(() => {
    if (!isOpen || savingTaskSession.current === editorSessionRef.current) return;
    const targetTaskId = String(initialTaskId || "").trim();
    if (!targetTaskId) return;
    if (selectedTaskId === targetTaskId && taskEditorMode === "edit") return;
    setTaskFilter("all");
    setAssigneeFilter("__all__");
    setTaskQuery("");
    let cancelled = false;
    void (async () => {
      const task = taskMap.get(targetTaskId) || (await loadTaskDetail(targetTaskId));
      if (cancelled || !task || savingTaskSession.current === editorSessionRef.current) return;
      if (taskStatus(task) === "archived") setArchivedExpanded(true);
      selectTask(task);
      onInitialTaskHandled?.();
    })();
    return () => {
      cancelled = true;
    };
  }, [
    initialTaskId,
    isOpen,
    loadTaskDetail,
    onInitialTaskHandled,
    selectTask,
    selectedTaskId,
    syncBusy,
    taskEditorMode,
    taskMap,
  ]);

  const closeTaskEditor = useCallback(() => {
    if (!confirmDiscardTaskChanges()) return;
    editorSessionRef.current += 1;
    setTaskStale("");
    setTaskEditorMode("none");
    setSelectedTaskId("");
    setTaskDraft(null);
    setSyncError("");
  }, [confirmDiscardTaskChanges]);

  const chooseTasksView = useCallback(
    (view: TasksView) => {
      setTasksView(view);
      saveTasksView(groupId, view);
    },
    [groupId],
  );

  // From a task to the backlog view, which then does what the intent asks.
  const goToBacklog = useCallback(
    (intent: BacklogIntent) => {
      if (!confirmDiscardTaskChanges()) return;
      editorSessionRef.current += 1;
      setTaskStale("");
      setTaskEditorMode("none");
      setSelectedTaskId("");
      setTaskDraft(null);
      setSyncError("");
      setActiveView("tasks");
      chooseTasksView("backlog");
      setBacklogIntent(intent);
    },
    [chooseTasksView, confirmDiscardTaskChanges],
  );

  // The backlog view calls back after its own writes, perhaps once the page has moved on. Each
  // call is bound to the Group it was made for: a late call from an earlier Group does nothing,
  // as task IDs repeat across Groups. The visit it returns marks when the call began.
  const backlogVisit = useCallback(() => {
    const visit = modalVisitRef.current;
    return visit.groupId === groupId ? visit : null;
  }, [groupId]);

  // Opens a task in the drawer over the backlog view, like a subtask link: only the latest
  // request applies, and a later selection or edit cancels it.
  const openTaskFromBacklog = useCallback(
    async (taskId: string, read: () => Promise<Task | null>) => {
      const visit = backlogVisit();
      if (!visit) return;
      const request = ++taskOpenSeqRef.current;
      const selected = selectedTaskIdRef.current;
      const draft = taskDraftRef.current;
      const task = await read();
      if (
        modalVisitRef.current !== visit ||
        taskOpenSeqRef.current !== request ||
        selectedTaskIdRef.current !== selected ||
        taskDraftRef.current !== draft
      ) {
        return;
      }
      if (!task) {
        setBoardError(
          tr("context.taskNotLoaded", "{{id}} could not be loaded. Try again.", { id: taskId }),
        );
        return;
      }
      if (taskStatus(task) === "archived") setArchivedExpanded(true);
      selectTask(task);
    },
    [backlogVisit, selectTask, tr],
  );

  const openTaskById = useCallback(
    (taskId: string) =>
      openTaskFromBacklog(
        taskId,
        async () =>
          taskMap.get(taskId) || (await loadTaskDetail(taskId)) || (await readTaskNow(taskId)),
      ),
    [loadTaskDetail, openTaskFromBacklog, readTaskNow, taskMap],
  );

  const showPromotedTask = useCallback(
    (taskId: string) => openTaskFromBacklog(taskId, () => readTaskNow(taskId)),
    [openTaskFromBacklog, readTaskNow],
  );

  // Links a task to the entry it was put back as. The task is read first: one that already
  // names this entry is done, perhaps by an earlier try, and one that names another is left
  // alone. The linked task is read again, so archiving it later is fenced on that version.
  const linkTaskSource = useCallback(
    async (taskId: string, source: BacklogSource): Promise<{ task: Task } | { error: string }> => {
      const visit = backlogVisit();
      if (!visit) return { error: "" };
      const isCurrent = () => modalVisitRef.current === visit;
      const fallback = tr("context.failedToApplyChanges", "Failed to apply changes");
      const linkedElsewhere = () => ({
        error: tr(
          "context.backlogTaskLinkedElsewhere",
          "{{id}} is already linked to another entry, so it was left as it is.",
          { id: taskId },
        ),
      });
      const read = await fetchTaskById(groupId, taskId);
      if (!isCurrent()) return { error: "" };
      if (!read.ok) return { error: taskWriteError(read.error, fallback) };
      const task = read.result.task;
      if (sameSource(task.source, source)) return { task };
      if (task.source) return linkedElsewhere();
      const resp = await updateCoordinationTask(groupId, taskId, { source }, task.rev);
      if (!isCurrent()) return { error: "" };
      if (!resp.ok) return { error: taskWriteError(resp.error, fallback) };
      await applyContextWriteback(resp);
      if (!isCurrent()) return { error: "" };
      await refreshTasks();
      const linked = await fetchTaskById(groupId, taskId);
      if (!isCurrent()) return { error: "" };
      // Without its new version, archiving it is refused rather than guessed.
      if (!linked.ok) return { task: { ...task, source, rev: undefined } };
      return sameSource(linked.result.task.source, source)
        ? { task: linked.result.task }
        : linkedElsewhere();
    },
    [applyContextWriteback, backlogVisit, groupId, refreshTasks, taskWriteError, tr],
  );

  // Archives the task as it was when the question was asked; a task changed since stays.
  const archiveTaskFromBacklog = useCallback(
    async (task: Task): Promise<string> => {
      const visit = backlogVisit();
      if (!visit) return "";
      const isCurrent = () => modalVisitRef.current === visit;
      const resp = await moveCoordinationTask(groupId, task.id, "archived", task.rev);
      if (!isCurrent()) return "";
      if (!resp.ok) {
        return resp.error?.code === "task_conflict"
          ? tr(
              "context.backlogArchiveChanged",
              "{{id}} has changed since, so it was not archived.",
              { id: task.id },
            )
          : taskWriteError(
              resp.error,
              tr("context.failedToApplyChanges", "Failed to apply changes"),
            );
      }
      await applyContextWriteback(resp);
      if (isCurrent()) await refreshTasks();
      return "";
    },
    [applyContextWriteback, backlogVisit, groupId, refreshTasks, taskWriteError, tr],
  );

  const clearBacklogIntent = useCallback(() => setBacklogIntent(null), []);
  const updateBacklogForm = useCallback(
    (update: (current: BacklogForm | null) => BacklogForm | null) => setBacklogForm(update),
    [],
  );

  // What the drawer shows of a task's backlog entry. An entry the file read cannot settle is
  // left out rather than guessed; a task goes back only to the entry it came from.
  const backlogSnapshot = backlog.snapshot;
  const backlogLoading = backlog.loading;
  const selectedTaskBacklogLink = useMemo<TaskBacklogLink | null>(() => {
    if (webReadOnly || taskEditorMode !== "edit" || !selectedTask) return null;
    const task = selectedTask;
    const status = taskStatus(task);
    const unfinished = status === "planned" || status === "active";
    const putBack = () => goToBacklog({ kind: "putBack", task });
    const source = task.source;
    if (!source) {
      return backlogSnapshot?.configured && backlogSnapshot.exists && unfinished
        ? { onPutBack: putBack }
        : null;
    }
    if (!backlogSnapshot) return backlogLoading ? { sourceTitle: "" } : null;
    const located = sourceInFile(backlogSnapshot, source)
      ? findEntryById(backlogSnapshot, source.entry_id)
      : null;
    if (!located) return { sourceTitle: null };
    return {
      sourceTitle: located.entry.title || source.entry_id,
      onShowSource: () => goToBacklog({ kind: "show", source }),
      onUpdateSource: () => goToBacklog({ kind: "return", task }),
      onPutBack: unfinished ? putBack : undefined,
    };
  }, [backlogLoading, backlogSnapshot, goToBacklog, selectedTask, taskEditorMode, webReadOnly]);

  const handleSwitchActiveView = useCallback(
    (next: ContextModalView) => {
      if (next !== "tasks") {
        if (!confirmDiscardTaskChanges()) return;
        editorSessionRef.current += 1;
        setTaskStale("");
        setTaskEditorMode("none");
        setSelectedTaskId("");
        setTaskDraft(null);
      }
      setActiveView(next);
      if (next === "instructions" && !agentsMdBusy && !editingAgentsMd) void loadAgentsMd();
    },
    [confirmDiscardTaskChanges, agentsMdBusy, editingAgentsMd, loadAgentsMd],
  );

  const handleModalClose = useCallback(() => {
    if (typeof window !== "undefined") {
      if (hasBacklogUnsaved) {
        const ok = window.confirm(
          hasSteeringUnsaved || hasTaskUnsaved
            ? tr(
                "context.unsavedAnyConfirm",
                "You have unsaved changes here. Discard them and close?",
              )
            : tr(
                "context.unsavedBacklogConfirm",
                "You have an unsaved backlog draft. Discard it and close?",
              ),
        );
        if (!ok) return;
      } else if (hasSteeringUnsaved && hasTaskUnsaved) {
        const ok = window.confirm(
          tr(
            "context.unsavedCloseConfirm",
            "You have unsaved project and task changes. Discard them and close?",
          ),
        );
        if (!ok) return;
      } else if (hasSteeringUnsaved) {
        const ok = window.confirm(
          tr("context.unsavedChangesConfirm", "You have unsaved changes. Discard them?"),
        );
        if (!ok) return;
      } else if (hasTaskUnsaved) {
        const ok = window.confirm(
          tr(
            "context.unsavedTaskConfirm",
            "You have unsaved task edits. Discard them and continue?",
          ),
        );
        if (!ok) return;
      }
    }
    onClose();
  }, [hasBacklogUnsaved, hasSteeringUnsaved, hasTaskUnsaved, onClose, tr]);

  // Escape during a keyboard drag cancels the drag alone. The board's drag
  // handling hears it after this modal does, whatever the modal does with it.
  const handleModalEscape = useCallback(() => {
    if (dragTaskId) return;
    if (taskEditorVisible && activeView === "tasks") closeTaskEditor();
    else handleModalClose();
  }, [activeView, closeTaskEditor, dragTaskId, handleModalClose, taskEditorVisible]);
  const { modalRef } = useModalA11y(isOpen, handleModalEscape);
  useChatObscuringView(isOpen);

  // Navigation that replaces this Group's context, such as opening a
  // notification for another Group, asks before unsaved edits are dropped.
  const dirtyOwner = useRef(Symbol("project context"));
  useEffect(() => {
    setWorkspaceDirty(
      dirtyOwner.current,
      isOpen && (hasTaskUnsaved || hasSteeringUnsaved || hasBacklogUnsaved),
    );
  }, [hasBacklogUnsaved, hasSteeringUnsaved, hasTaskUnsaved, isOpen]);
  useEffect(() => {
    const owner = dirtyOwner.current;
    return () => setWorkspaceDirty(owner, false);
  }, []);
  const closeAgentsMdExpanded = useCallback(() => setAgentsMdExpanded(false), []);
  const { modalRef: agentsMdExpandedRef } = useModalA11y(agentsMdExpanded, closeAgentsMdExpanded);
  const agentsMdScrimRef = useScrimEntry<HTMLDivElement>(agentsMdExpanded);

  const handleSaveBrief = useCallback(async () => {
    if (!groupId) return;
    const changes = briefChanges(briefStart, briefDraft, startConstraints.list);
    if (!Object.keys(changes).length) {
      setEditingBrief(false);
      return;
    }
    const visit = modalVisitRef.current;
    const isCurrent = () => modalVisitRef.current === visit;
    setSyncBusy(true);
    setSyncError("");
    try {
      const resp = await updateCoordinationBrief(groupId, changes, startConstraints.rev);
      if (!resp.ok && resp.error.code === "version_conflict") {
        await onSyncContext();
        if (isCurrent())
          setSyncError(
            tr(
              "context.constraintsChanged",
              "The constraints have just changed, so nothing was saved. Copy what you wrote, cancel, then edit again.",
            ),
          );
        return;
      }
      const nextResp = await applyContextWriteback(resp);
      if (!nextResp.ok) {
        if (isCurrent()) {
          setSyncError(
            nextResp.error?.message ||
              resp.error?.message ||
              tr("context.failedToApplyChanges", "Failed to apply changes"),
          );
        }
        return;
      }
      if (isCurrent()) setEditingBrief(false);
    } finally {
      if (isCurrent()) setSyncBusy(false);
    }
  }, [applyContextWriteback, briefDraft, briefStart, groupId, onSyncContext, startConstraints, tr]);

  const handleSaveTask = useCallback(async () => {
    if (!groupId || !taskDraft) return;
    const title = taskDraft.title.trim();
    if (!title) {
      setSyncError(tr("context.taskTitleRequired", "Task title is required."));
      return;
    }

    const visit = modalVisitRef.current;
    const session = editorSessionRef.current;
    if (savingTaskSession.current === session) return;
    const isCurrent = () => modalVisitRef.current === visit;
    // The board is read again for any drawer; the draft, its errors and the
    // drawer itself only while it is the one that saved.
    const inEditor = () => isCurrent() && editorSessionRef.current === session;

    // A new task is sent with a request id the daemon knows it by. A try that
    // fails keeps its id for the task as sent: when it was written after all,
    // as when the answer was lost, sending the same again finds that task
    // instead of making another.
    let create: {
      op: Record<string, unknown>;
      sent: string;
      requestId: string;
      /** An earlier try under this id may have been written. */
      mayExist: boolean;
    } | null = null;
    if (taskEditorMode === "create") {
      const op = {
        op: "task.create",
        title,
        outcome: taskDraft.outcome,
        status: taskDraft.status || "planned",
        assignee: taskDraft.assignee.trim() || null,
        priority: taskDraft.priority.trim() || null,
        parent_id: taskDraft.parentId.trim() || null,
        blocked_by: parseLineList(taskDraft.blockedBy),
        waiting_on: taskDraft.waitingOn,
        handoff_to: taskDraft.handoffTo.trim() || null,
        task_type: taskDraft.taskType,
        notes: taskDraft.notes,
        checklist: checklistToSave(taskDraft.checklist),
      };
      const sent = JSON.stringify(op);
      const last = lastCreateRef.current?.session === session ? lastCreateRef.current : null;
      // Changed since: the old id names what was sent then, so a new one is
      // used, which makes a second task if that try went through. That is
      // asked first.
      if (
        last?.mayExist &&
        last.sent !== sent &&
        typeof window !== "undefined" &&
        !window.confirm(
          tr(
            "context.createMayExist",
            "Your last try may have created this task already. Create it with your changes anyway? That may make a second task.",
          ),
        )
      ) {
        return;
      }
      const again = last?.sent === sent ? last : null;
      create = {
        op,
        sent,
        requestId: again?.requestId || newClientId(),
        mayExist: again?.mayExist ?? false,
      };
    }

    // The editor holds still while saving, so the draft is what gets saved.
    savingTaskSession.current = session;
    setSyncBusy(true);
    setSyncError("");
    try {
      if (create) {
        const { op, sent, requestId, mayExist } = create;
        const resp = await contextSync(groupId, [{ ...op, client_request_id: requestId }]);
        if (!resp.ok) {
          if (!inEditor()) return;
          const code = String(resp.error?.code || "");
          const lost = ANSWER_UNCONFIRMED.has(code);
          // Only a refusal before the write shows nothing was made, and only
          // by this try: one refused under the same id says nothing about an
          // earlier one.
          lastCreateRef.current = {
            session,
            sent,
            requestId,
            mayExist: mayExist || !REFUSED_BEFORE_WRITE.has(code),
          };
          setSyncError(
            lost
              ? tr(
                  "context.createUnconfirmed",
                  "Creating the task could not be confirmed, so it may already exist. Create it again as it is to finish without making a second one.",
                )
              : resp.error?.message ||
                  tr("context.failedToApplyChanges", "Failed to apply changes"),
          );
          return;
        }
        // It exists now, made by this try or by an earlier one sent the same.
        lastCreateRef.current = null;
        await applyContextWriteback(resp);
        if (!isCurrent()) return;
        await refreshTasks();
        if (!inEditor()) return;
        editorSessionRef.current += 1;
        setTaskEditorMode("none");
        setSelectedTaskId("");
        setTaskDraft(null);
        return;
      }

      if (!selectedTask) {
        setSyncError(
          tr("context.taskGoneSave", "This task no longer exists, so it cannot be saved."),
        );
        return;
      }
      const taskId = selectedTask.id;
      // The task as the daemon has it now, read once the board has caught up
      // with the write.
      const readBack = async () => {
        if (!isCurrent()) return null;
        const latest = await readTaskNow(taskId);
        return inEditor() ? latest : null;
      };
      // Only what the draft changed is sent, fenced on the revision the draft
      // was made from: a task changed since is not overwritten.
      const resp = await updateCoordinationTask(
        groupId,
        taskId,
        taskDraftPatch(taskDraft),
        taskDraft.base.rev,
      );
      if (!resp.ok) {
        if (!inEditor()) return;
        const code = String(resp.error?.code || "");
        if (code === "task_conflict") {
          setTaskStale("changed");
          setTaskRefusals((count) => count + 1);
          void readTaskNow(taskId);
          return;
        }
        // Gone, by the daemon's own word: the editor shows so at once,
        // keeping the draft, even if the board cannot be read again.
        if (code === "task_not_found") {
          forgetTask(taskId);
          setTaskRefusals((count) => count + 1);
          void refreshTasks();
          return;
        }
        if (REFUSED_BEFORE_WRITE.has(code)) {
          setSyncError(
            taskWriteError(
              resp.error,
              tr("context.failedToApplyChanges", "Failed to apply changes"),
            ),
          );
          return;
        }
        // Whether it was saved is not known; the task as it is now tells, if
        // it is read with its revision. Saving again is safe either way: it is
        // fenced on the same revision.
        const latest = await readBack();
        if (!inEditor()) return;
        const read = latest && isTaskRevision(latest.rev) ? latest : null;
        if (read && taskHoldsDraftSave(read, taskDraft)) {
          setTaskDraft(taskToDraft(read));
        } else if (read && read.rev === taskDraft.base.rev) {
          setSyncError(tr("context.taskNotSaved", "Your changes were not saved. Try again."));
        } else if (read) {
          setTaskStale("changed");
          setTaskRefusals((count) => count + 1);
        } else {
          setSyncError(
            tr(
              "context.taskSaveUnconfirmed",
              "It could not be confirmed whether your changes were saved. Saving again will not apply them twice.",
            ),
          );
        }
        return;
      }
      // Saved. Reading the context again can fail without undoing that.
      await applyContextWriteback(resp);
      const saved = await readBack();
      if (!inEditor()) return;
      // Saved, but not read with its revision: the draft keeps what was saved,
      // and saving again waits for a reload, as the next save is fenced on it.
      if (saved && isTaskRevision(saved.rev)) setTaskDraft(taskToDraft(saved));
      else setTaskStale("unconfirmed");
    } finally {
      if (savingTaskSession.current === session) savingTaskSession.current = null;
      if (isCurrent()) setSyncBusy(false);
    }
  }, [
    applyContextWriteback,
    forgetTask,
    groupId,
    readTaskNow,
    refreshTasks,
    selectedTask,
    taskDraft,
    taskEditorMode,
    taskWriteError,
    tr,
  ]);

  // A deletion removes the task's whole subtree, so it is fenced on what the
  // user confirmed: the task and its subtree as one read showed them.
  const handleDeleteTask = useCallback(
    async (task: Task) => {
      if (!groupId) return;
      const deleteInfo = deleteInfoById[task.id];
      if (!deleteInfo?.allowed) return;
      if (!confirmDiscardTaskChanges()) return;
      if (typeof window !== "undefined") {
        // The subtree's total counts the task itself; the user is told of the ones below it.
        const confirmed = window.confirm(
          deleteInfo.total > 1
            ? tr(
                "context.deleteTaskCascadeConfirm",
                'Delete task "{{title}}" and its {{count}} unexecuted tasks?',
                { title: taskTitle(task) || task.id, count: deleteInfo.total - 1 },
              )
            : tr("context.deleteTaskConfirm", 'Delete task "{{title}}" permanently?', {
                title: taskTitle(task) || task.id,
              }),
        );
        if (!confirmed) return;
      }

      const visit = modalVisitRef.current;
      const session = editorSessionRef.current;
      const isCurrent = () => modalVisitRef.current === visit;
      const inEditor = () => isCurrent() && editorSessionRef.current === session;
      setSyncBusy(true);
      setSyncError("");
      try {
        const resp = await deleteCoordinationTaskConfirmed(groupId, task.id, {
          rev: deleteInfo.rev,
          total: deleteInfo.total,
          tasksVersion: deleteInfo.tasksVersion,
        });
        if (!resp.ok) {
          const error = resp.error;
          if (!inEditor()) return;
          if (error?.code === "task_changed" || error?.code === "task_conflict") {
            setSyncError(
              tr(
                "context.taskDeleteChanged",
                "Something changed after you confirmed, so nothing was deleted. Check the task and confirm again.",
              ),
            );
            void readTaskNow(task.id);
          } else if (error?.code === "task_not_found") {
            // Already gone, by the daemon's own word: the editor shows so.
            forgetTask(task.id);
            void refreshTasks();
          } else {
            setSyncError(
              taskWriteError(error, tr("context.failedToDeleteTask", "Failed to delete task")),
            );
            // Unless refused outright, it may be gone: reading it shows which.
            if (!REFUSED_BEFORE_WRITE.has(String(error?.code || ""))) void readTaskNow(task.id);
          }
          return;
        }
        await applyContextWriteback(resp);
        if (!isCurrent()) return;
        if (inEditor()) {
          editorSessionRef.current += 1;
          setTaskEditorMode("none");
          setSelectedTaskId("");
          setTaskDraft(null);
        }
        forgetTask(task.id);
        await refreshTasks();
      } finally {
        if (isCurrent()) setSyncBusy(false);
      }
    },
    [
      applyContextWriteback,
      confirmDiscardTaskChanges,
      deleteInfoById,
      forgetTask,
      groupId,
      readTaskNow,
      refreshTasks,
      taskWriteError,
      tr,
    ],
  );

  // Drop the edits. An existing task loads its latest version, which is also
  // the way out of a draft that went stale.
  const handleResetTask = useCallback(async () => {
    if (!taskDraft) return;
    setSyncError("");
    if (taskEditorMode === "create") {
      setTaskDraft({ ...taskDraft.base.fields, base: taskDraft.base });
      return;
    }
    if (!selectedTaskId) return;
    const visit = modalVisitRef.current;
    const draft = taskDraft;
    const latest = await readTaskNow(selectedTaskId);
    // A later edit, selection or visit wins over this reload.
    if (modalVisitRef.current !== visit || taskDraftRef.current !== draft) return;
    // Only a task just read, with its revision, replaces the draft: what is
    // cached may be what went stale, and a deleted task shows as such.
    if (!latest || !isTaskRevision(latest.rev)) {
      setSyncError(
        tr(
          "context.taskReloadFailed",
          "The latest version could not be loaded, so your edits are kept. Try again.",
        ),
      );
      return;
    }
    setTaskStale("");
    setTaskDraft(taskToDraft(latest));
  }, [readTaskNow, selectedTaskId, taskDraft, taskEditorMode, tr]);

  const handleOpenCreate = useCallback(
    (status: BoardStatus = "planned", parentId = "") => {
      if (!canSwitchTask()) return;
      editorSessionRef.current += 1;
      setTaskStale("");
      setTaskEditorMode("create");
      setSelectedTaskId("");
      setTaskDraft(emptyTaskDraft(status, parentId));
      setSyncError("");
      setBoardError("");
      setActiveView("tasks");
    },
    [canSwitchTask],
  );

  const handleEditAgentsMd = useCallback(async () => {
    const visit = modalVisitRef.current;
    const loaded = await loadAgentsMd(true);
    if (modalVisitRef.current !== visit || !loaded) return;
    setAgentsMdText(String(loaded.content || ""));
    setEditingAgentsMd(true);
  }, [loadAgentsMd]);

  const handleSaveAgentsMd = useCallback(async () => {
    if (!groupId || !agentsMd?.path) return;
    const visit = modalVisitRef.current;
    const isCurrent = () => modalVisitRef.current === visit;
    agentsMdReadSeqRef.current += 1;
    setAgentsMdBusy(true);
    setAgentsMdError("");
    setAgentsMdNotice("");
    setNotifyError("");
    try {
      const resp = await apiJson<AgentsMdInfo>(
        `/api/v1/groups/${encodeURIComponent(groupId)}/agents_md`,
        {
          method: "PUT",
          body: JSON.stringify({ content: agentsMdText, expected_path: agentsMd.path }),
        },
      );
      if (!resp.ok) {
        if (isCurrent()) {
          setAgentsMdError(
            resp.error?.message || tr("context.failedToSaveAgentsMd", "Failed to save AGENTS.md"),
          );
        }
        return;
      }
      if (isCurrent()) {
        setAgentsMd(resp.result);
        setEditingAgentsMd(false);
      }

      let notice = tr("context.agentsMdSaved", "AGENTS.md saved.");
      if (notifyAgents) {
        const notifyResp = await apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/send`, {
          method: "POST",
          body: JSON.stringify({
            text: notifyMessage,
            by: "user",
            to: ["@all"],
            message_mode: "send",
            path: "",
          }),
        });
        if (!notifyResp.ok) {
          if (isCurrent()) {
            setNotifyError(
              notifyResp.error?.message || tr("context.failedToNotify", "Failed to notify agents"),
            );
          }
          notice = tr(
            "context.agentsMdSavedNotifyFailed",
            "AGENTS.md saved, but chat notification failed.",
          );
        } else {
          notice = tr(
            "context.agentsMdSavedAndNotified",
            "AGENTS.md saved and the team was notified in chat.",
          );
        }
      }
      if (isCurrent()) {
        setAgentsMdNotice(notice);
        setNotifyAgents(false);
      }
    } finally {
      if (isCurrent()) setAgentsMdBusy(false);
    }
  }, [agentsMd?.path, groupId, notifyAgents, notifyMessage, agentsMdText, tr]);

  const startBriefEdit = useCallback(() => {
    // What has not been read yet is not an empty brief, and must not be saved over the real one.
    if (!briefRead) return;
    if (!editingBrief) {
      const start = briefToDraft(brief);
      setBriefStart(start);
      setStartConstraints({
        list: brief?.constraints,
        rev: context?.coordination?.constraints_rev,
      });
      setBriefDraft(start);
    }
    setEditingBrief(true);
  }, [brief, briefRead, context, editingBrief]);

  // Cancel asks before dropping edits, as Escape, the close key and the task editor do.
  const cancelBriefEdit = useCallback(() => {
    if (
      hasBriefUnsaved &&
      !window.confirm(
        tr("context.unsavedChangesConfirm", "You have unsaved changes. Discard them?"),
      )
    )
      return;
    setEditingBrief(false);
    setBriefDraft(briefToDraft(brief));
  }, [brief, hasBriefUnsaved, tr]);

  // The guarded close asks about unsaved edits; the message shows only once it closed.
  const openMessage = (eventId: string) => {
    handleModalClose();
    if (!useModalStore.getState().modals.context) onOpenMessage?.(eventId);
  };

  const agentsMdPanel = (
    <AgentsMdPanel
      expanded={false}
      isDark={isDark}
      tr={tr}
      ui={ui}
      agentsMdBusy={agentsMdBusy}
      agentsMdError={agentsMdError}
      agentsMdNoScope={agentsMdNoScope}
      notifyError={notifyError}
      agentsMdNotice={agentsMdNotice}
      agentsMdPathLabel={agentsMdPathLabel}
      editingAgentsMd={editingAgentsMd}
      agentsMd={agentsMd}
      agentsMdText={agentsMdText}
      notifyAgents={notifyAgents}
      onExpand={() => setAgentsMdExpanded(true)}
      onCancelEdit={() => {
        setEditingAgentsMd(false);
        setAgentsMdText(String(agentsMd?.content || ""));
        setNotifyAgents(false);
      }}
      onEditAgentsMd={() => void handleEditAgentsMd()}
      onAgentsMdTextChange={setAgentsMdText}
      onNotifyAgentsChange={setNotifyAgents}
      onSaveAgentsMd={() => void handleSaveAgentsMd()}
    />
  );

  if (!isOpen) return null;

  const renderTaskEditor = (singlePane: boolean) => (
    <TaskEditorPanel
      key={editorSessionRef.current}
      openingItem={openingItem}
      closeLabel={singlePane ? tr("context.backToTasks", "Back to tasks") : undefined}
      tr={tr}
      ui={ui}
      taskEditorMode={taskEditorMode}
      taskDraft={taskDraft}
      hasTaskUnsaved={hasTaskUnsaved}
      syncBusy={syncBusy}
      error={syncError}
      taskGone={taskGone}
      taskStale={
        taskStale || (!syncBusy && hasTaskUnsaved && taskChangedElsewhere ? "changed" : "")
      }
      selectedTask={selectedTask}
      subtasks={selectedSubtasks}
      assigneeChoices={assigneeChoices}
      parentChoices={activeTaskOptions}
      selectedTaskDeleteInfo={selectedTaskDeleteInfo}
      selectedTaskDeleteHint={selectedTaskDeleteHint}
      taskWorkflowCoverage={taskWorkflowCoverage}
      taskTypeId={taskDraft?.taskType || "standard"}
      selectedTaskType={selectedTaskType}
      titleRef={taskTitleRef}
      setTaskDraft={setTaskDraft}
      onTaskTypeChange={(nextTaskTypeId) =>
        setTaskDraft((prev) => (prev ? { ...prev, taskType: nextTaskTypeId } : prev))
      }
      refusals={taskRefusals}
      onResetTask={() => void handleResetTask()}
      onClose={closeTaskEditor}
      onViewConversation={
        !webReadOnly && selectedTask && taskEditorMode !== "create"
          ? () => {
              // The guarded close asks about unsaved edits; the view opens only once it closed.
              const taskId = selectedTask.id;
              const title = String(selectedTask.title || "");
              handleModalClose();
              if (!useModalStore.getState().modals.context)
                openTaskConversation(groupId, taskId, title);
            }
          : undefined
      }
      onDeleteSelectedTask={() => {
        if (selectedTask) void handleDeleteTask(selectedTask);
      }}
      onSaveTask={() => void handleSaveTask()}
      onOpenTask={openSubtask}
      onAddSubtask={() => {
        if (selectedTask) handleOpenCreate("planned", selectedTask.id);
      }}
      backlogLink={selectedTaskBacklogLink}
    />
  );

  const views: { value: ContextModalView; label: string }[] = [
    { value: "tasks", label: tr("context.tasks", "Tasks") },
    { value: "instructions", label: tr("context.agentsMd", "AGENTS.md") },
    { value: "agents", label: tr("context.agents", "Agent State") },
    { value: "self_evolving_skills", label: tr("context.skillsTab", "Skills") },
  ];

  return (
    <ActorNamesContext.Provider value={actorName}>
      <ModalFrame
        isDark={isDark}
        onClose={handleModalClose}
        titleId="context-modal-title"
        title={
          <span className="flex min-w-0 items-baseline gap-x-3">
            <span className="max-w-full shrink-0 truncate font-semibold">
              <span className="sm:hidden">{tr("layout:contextButton", "Context")}</span>
              <span className="hidden sm:inline">{tr("context.title", "Project Context")}</span>
            </span>
            <span
              title={groupTitle || groupId}
              className="min-w-0 truncate text-sm font-normal text-[var(--color-text-secondary)]"
            >
              {groupTitle || groupId}
            </span>
          </span>
        }
        closeAriaLabel={tr("context.closeAria", "Close context modal")}
        panelClassName="h-full w-full overflow-hidden rounded-none sm:h-[94vh] sm:max-w-[96vw]"
        headerClassName="!px-4 !pb-2 sm:!px-5"
        modalRef={modalRef}
      >
        <div
          ref={navigationRef}
          data-context-tabs
          className="shrink-0 border-b border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)]"
        >
          <UnderlineTabs
            ariaLabel={tr("context.tabsAria", "Context sections")}
            idBase={navigationId}
            activation="manual"
            showDivider={false}
            className="px-4 sm:px-5"
            activeId={activeView}
            tabs={views.map(({ value, label }) => ({ id: value, label }))}
            onChange={(id) => handleSwitchActiveView(id as ContextModalView)}
          />
        </div>
        <TaskDetailLayout
          scrollRef={contentRef}
          isDark={isDark}
          detailLabel={
            taskEditorMode === "create"
              ? tr("context.newTask", "New task")
              : tr("context.taskDetails", "Task editor")
          }
          resizeLabel={tr("context.resizeTaskDetail", "Resize task details")}
          renderDetail={taskEditorVisible && activeView === "tasks" ? renderTaskEditor : undefined}
        >
          <div className="flex min-h-full flex-col gap-4 p-4 sm:p-5">
            {[boardError, taskEditorVisible ? "" : syncError].map((message, index) =>
              message ? (
                <SettingsNotice key={index} tone="error" className="break-words">
                  {message}
                </SettingsNotice>
              ) : null,
            )}

            {views.map(({ value }) => (
              <div
                key={value}
                role="tabpanel"
                id={`${navigationId}-panel-${value}`}
                aria-labelledby={`${navigationId}-tab-${value}`}
                hidden={activeView !== value}
                tabIndex={0}
                className="min-w-0 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
              >
                {activeView === value &&
                  (value === "tasks" ? (
                    <div className="space-y-4">
                      {webReadOnly ? null : (
                        <UnderlineTabs
                          ariaLabel={tr("context.tasksViewLabel", "Task view")}
                          idBase="context-tasks-view"
                          activeId={tasksView}
                          tabs={[
                            {
                              id: "board",
                              label: tr("context.taskBoard", "Task board"),
                              panelId: "context-tasks-view-panel",
                            },
                            {
                              id: "backlog",
                              label: tr("context.backlog", "Backlog"),
                              panelId: "context-tasks-view-panel",
                            },
                          ]}
                          onChange={(id) => chooseTasksView(id as TasksView)}
                        />
                      )}
                      {showingBacklog ? (
                        <div
                          role="tabpanel"
                          id="context-tasks-view-panel"
                          aria-labelledby="context-tasks-view-tab-backlog"
                        >
                          <BacklogPanel
                            // What it says and asks belongs to one Group's folder.
                            key={`${groupId}\n${backlogScopeKey}\n${backlogScopeUrl}`}
                            backlog={backlog}
                            scopeState={backlogScopeState}
                            form={backlogForm}
                            setForm={updateBacklogForm}
                            intent={backlogIntent}
                            onIntentDone={clearBacklogIntent}
                            isDark={isDark}
                            tr={tr}
                            ui={ui}
                            onOpenTask={(taskId) => void openTaskById(taskId)}
                            onTaskPromoted={showPromotedTask}
                            onLinkSource={linkTaskSource}
                            onArchiveTask={archiveTaskFromBacklog}
                          />
                        </div>
                      ) : (
                        <div
                          role={webReadOnly ? undefined : "tabpanel"}
                          id="context-tasks-view-panel"
                          aria-labelledby={webReadOnly ? undefined : "context-tasks-view-tab-board"}
                          className="space-y-4"
                        >
                          <WorkingSummaryPanel
                            tr={tr}
                            ui={ui}
                            groupId={groupId}
                            readOnly={webReadOnly}
                            startOpen={initialPlace === "constraints"}
                            loaded={briefRead}
                            brief={brief}
                            constraints={constraintEntries(context)}
                            tasksSummary={tasksSummary}
                            attentionCounts={attentionCounts}
                            unassignedCount={unassignedCount}
                            editingBrief={editingBrief}
                            briefDraft={briefDraft}
                            briefUnsaved={hasBriefUnsaved}
                            syncBusy={syncBusy}
                            onStartBriefEdit={startBriefEdit}
                            onCancelBriefEdit={cancelBriefEdit}
                            onSaveBrief={() => void handleSaveBrief()}
                            onBriefDraftChange={(updater) => setBriefDraft((prev) => updater(prev))}
                            onOpenMessage={openMessage}
                          />

                          <TaskBoard
                            tr={tr}
                            ui={ui}
                            syncBusy={syncBusy}
                            taskQuery={taskQuery}
                            assigneeFilter={assigneeFilter}
                            assigneeOptions={assigneeOptions}
                            taskFilter={taskFilter}
                            tasksSummary={tasksSummary}
                            attentionCounts={attentionCounts}
                            unassignedCount={unassignedCount}
                            hasArchivedTasks={hasArchivedTasks}
                            archivedExpanded={archivedExpanded}
                            hasVisibleTasks={hasVisibleTasks}
                            hiddenArchivedMatches={hiddenArchivedMatches}
                            filteredBoard={filteredBoard}
                            columnPages={taskColumnPages}
                            taskLoading={taskLoading}
                            taskLoadError={taskLoadError}
                            matchingCount={taskMatchingCount}
                            searchQuery={taskSearchQuery}
                            taskMap={taskMap}
                            subtaskProgress={subtaskProgress}
                            selectedTaskId={selectedTaskId}
                            dragTaskId={dragTaskId}
                            sensors={sensors}
                            onTaskQueryChange={setTaskQuery}
                            onAssigneeFilterChange={setAssigneeFilter}
                            onTaskFilterChange={setTaskFilter}
                            onClearFilters={() => {
                              setTaskQuery("");
                              setTaskFilter("all");
                              setAssigneeFilter("__all__");
                            }}
                            onArchivedExpandedChange={setArchivedExpanded}
                            onOpenCreate={handleOpenCreate}
                            onDragStart={handleDragStart}
                            onDragEnd={handleDragEnd}
                            onDragCancel={() => setDragTaskId("")}
                            onSelectTask={selectTask}
                            onMoveTaskToStatus={(task, nextStatus) =>
                              void moveTaskToStatus(task, nextStatus)
                            }
                            onRestoreTask={(task) => void restoreTask(task)}
                            onLoadMore={(status) => void loadMoreTasks(status)}
                            onRetryLoad={() => void refreshTasks()}
                          />
                        </div>
                      )}
                    </div>
                  ) : value === "instructions" ? (
                    agentsMdPanel
                  ) : value === "agents" ? (
                    <AgentsView agents={agents} tr={tr} ui={ui} />
                  ) : (
                    <CapabilitiesTab
                      isDark={isDark}
                      isActive={isOpen && activeView === "self_evolving_skills"}
                      groupId={groupId}
                      surface="selfEvolving"
                    />
                  ))}
              </div>
            ))}
          </div>
        </TaskDetailLayout>
      </ModalFrame>

      {agentsMdExpanded && typeof document !== "undefined"
        ? createPortal(
            <div
              className="fixed inset-0 z-[70]"
              role="dialog"
              aria-modal="true"
              aria-label={tr("context.agentsMd", "AGENTS.md")}
            >
              {/* The draft lives in this modal, so collapsing from the dark area keeps it. */}
              <div
                ref={agentsMdScrimRef}
                className="absolute inset-0 glass-overlay"
                onPointerDown={closeAgentsMdExpanded}
                aria-hidden="true"
              />
              <div ref={agentsMdExpandedRef} className={settingsDialogPanelClass("xl")}>
                <div className="flex shrink-0 justify-end border-b border-[var(--glass-border-subtle)] px-3 py-2 sm:px-4 sm:py-3">
                  <button
                    type="button"
                    className={ui.buttonSecondaryClass}
                    onClick={() => setAgentsMdExpanded(false)}
                  >
                    {tr("common:close", "Close")}
                  </button>
                </div>
                <div className={settingsDialogBodyClass}>
                  <AgentsMdPanel
                    expanded
                    isDark={isDark}
                    tr={tr}
                    ui={ui}
                    agentsMdBusy={agentsMdBusy}
                    agentsMdError={agentsMdError}
                    agentsMdNoScope={agentsMdNoScope}
                    notifyError={notifyError}
                    agentsMdNotice={agentsMdNotice}
                    agentsMdPathLabel={agentsMdPathLabel}
                    editingAgentsMd={editingAgentsMd}
                    agentsMd={agentsMd}
                    agentsMdText={agentsMdText}
                    notifyAgents={notifyAgents}
                    onExpand={() => {}}
                    onCancelEdit={() => {
                      setEditingAgentsMd(false);
                      setAgentsMdText(String(agentsMd?.content || ""));
                      setNotifyAgents(false);
                    }}
                    onEditAgentsMd={() => void handleEditAgentsMd()}
                    onAgentsMdTextChange={setAgentsMdText}
                    onNotifyAgentsChange={setNotifyAgents}
                    onSaveAgentsMd={() => void handleSaveAgentsMd()}
                  />
                </div>
              </div>
            </div>,
            document.body,
          )
        : null}
    </ActorNamesContext.Provider>
  );
}

function taskTitle(task: Task | null | undefined): string {
  if (!task) return "";
  return String(task.title || task.id || "").trim();
}
