import { useLayoutEffect, useRef, type ReactNode } from "react";
import { classNames } from "../../../utils/classNames";
import { SelectCombobox } from "../../SelectCombobox";
import type { ContextTranslator, TaskFilterValue } from "../model";
import type { ContextModalUi } from "../ui";
import { useActorName } from "../actorNames";
import { useScrollEdges } from "../../../hooks/useScrollEdges";

interface AttentionCounts {
  blocked: number;
  waitingUser: number;
  pendingHandoffs: number;
}

export function TaskBoardToolbar({
  tr,
  ui,
  syncBusy,
  taskQuery,
  assigneeFilter,
  assigneeOptions,
  taskFilter,
  tasksSummary,
  attentionCounts,
  unassignedCount,
  hasArchivedTasks,
  archivedExpanded,
  matchingCount,
  actions,
  jump,
  onTaskQueryChange,
  onAssigneeFilterChange,
  onTaskFilterChange,
  onClearFilters,
  onArchivedExpandedChange,
}: {
  tr: ContextTranslator;
  ui: ContextModalUi;
  syncBusy: boolean;
  taskQuery: string;
  assigneeFilter: string;
  assigneeOptions: string[];
  taskFilter: TaskFilterValue;
  tasksSummary: { total?: number };
  attentionCounts: AttentionCounts;
  unassignedCount: number;
  hasArchivedTasks: boolean;
  archivedExpanded: boolean;
  matchingCount?: number | null;
  /** The board's own actions, kept on the toolbar's row. */
  actions?: ReactNode;
  /** Column navigation, held in the same sticky layer as the filters. */
  jump?: ReactNode;
  onTaskQueryChange: (value: string) => void;
  onAssigneeFilterChange: (value: string) => void;
  onTaskFilterChange: (value: TaskFilterValue) => void;
  onClearFilters: () => void;
  onArchivedExpandedChange: (value: boolean) => void;
}) {
  const actorName = useActorName();
  const filters: Array<[TaskFilterValue, string, number]> = [
    ["all", tr("context.all", "All"), Number(tasksSummary.total || 0)],
    ["blocked", tr("context.blocked", "Blocked"), attentionCounts.blocked],
    ["waiting_user", tr("context.waitingUser", "Waiting user"), attentionCounts.waitingUser],
    ["handoff", tr("context.pendingHandoffs", "Pending handoffs"), attentionCounts.pendingHandoffs],
    ["unassigned", tr("context.unassigned", "Unassigned"), unassignedCount],
  ];
  // The counts cover every task, so a search or assignee filter would make
  // them misstate the board. A filter with no tasks still has none then.
  const countsApply = !taskQuery.trim() && assigneeFilter === "__all__";
  const filtered = Boolean(
    taskQuery.trim() || assigneeFilter !== "__all__" || taskFilter !== "all",
  );

  const searchInput = (
    <input
      value={taskQuery}
      onChange={(event) => onTaskQueryChange(event.target.value)}
      onKeyDown={(event) => {
        // Escape first clears the search; with nothing typed it closes the panel as elsewhere.
        // One that only cancels an IME composition does neither.
        if (event.key !== "Escape") return;
        const composing = event.nativeEvent.isComposing || event.keyCode === 229;
        if (!composing && !taskQuery) return;
        event.preventDefault();
        event.stopPropagation();
        if (!composing) onTaskQueryChange("");
      }}
      className={ui.inputClass}
      aria-label={tr("context.searchTasks", "Search tasks, including checklist items")}
      placeholder={tr("common:search", "Search")}
    />
  );
  const assigneeSelect = (
    <SelectCombobox
      items={[
        { value: "__all__", label: tr("context.allAssignees", "All assignees") },
        { value: "__unassigned__", label: tr("context.unassignedOnly", "Unassigned only") },
        ...assigneeOptions.map((assignee) => ({ value: assignee, label: actorName(assignee) })),
      ]}
      value={assigneeFilter}
      onChange={onAssigneeFilterChange}
      ariaLabel={tr("context.assignee", "Assignee")}
      className={classNames(ui.inputClass, "w-full px-2 lg:w-[14rem] lg:px-4")}
      contentClassName="min-w-[min(16rem,calc(100vw-1rem))]"
      wrapOptionLabels
      searchable
    />
  );
  const filterButtons = filters
    .filter(([value, , count]) => value === "all" || count > 0 || taskFilter === value)
    .map(([value, label, count]) => (
      <button
        key={value}
        type="button"
        aria-pressed={taskFilter === value}
        onClick={() => onTaskFilterChange(value)}
        className={classNames(
          ui.chipBaseClass,
          taskFilter === value
            ? "border-transparent bg-[var(--primary)] text-[var(--primary-foreground)]"
            : "border-[var(--glass-border-subtle)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)]",
        )}
      >
        {countsApply ? `${label} · ${count}` : label}
      </button>
    ));
  const syncing = syncBusy ? (
    <span className={classNames("text-xs italic", ui.mutedTextClass)}>
      {tr("context.applyingChanges", "Applying changes…")}
    </span>
  ) : null;
  const matching =
    typeof matchingCount === "number" ? (
      <p className={classNames("text-xs", ui.mutedTextClass)} role="status">
        {tr("context.matchingTasks", "{{count}} matching tasks", { count: matchingCount })}
      </p>
    ) : null;

  const stickyRef = useRef<HTMLDivElement>(null);
  // On phones this row scrolls sideways: shade the side that hides more keys.
  const controlsRef = useRef<HTMLDivElement>(null);
  useScrollEdges(controlsRef);
  const jumpLayerRef = useRef<HTMLDivElement>(null);
  const hasJumpLayer = Boolean(jump || syncing || matching);
  // Keyboard focus has to scroll clear of the pinned layer. Wrapping, the text
  // size, the touch keys' pixel floor and the status line all change its height,
  // so the scroller gets the measured height, which the stylesheet pads by.
  useLayoutEffect(() => {
    const sticky = stickyRef.current;
    const scroll = sticky?.closest<HTMLElement>("[data-context-scroll]");
    if (!sticky || !scroll) return;
    const jumpLayer = jumpLayerRef.current;
    const update = () => {
      // Below 768px the outer layer has no box and only the jump layer is pinned.
      const height = Math.max(
        sticky.getBoundingClientRect().height,
        jumpLayer?.getBoundingClientRect().height ?? 0,
      );
      scroll.style.setProperty("--taskboard-pinned-height", `${Math.ceil(height)}px`);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(sticky, { box: "border-box" });
    if (jumpLayer) observer.observe(jumpLayer, { box: "border-box" });
    return () => {
      observer.disconnect();
      scroll.style.removeProperty("--taskboard-pinned-height");
    };
  }, [hasJumpLayer]);

  // On phones only the column jump and status stay pinned. Keep the assignee
  // beside search so the scrolling row starts with Clear or the task filters.
  return (
    <div ref={stickyRef} data-taskboard-sticky className="flex flex-col gap-2">
      <div data-taskboard-toolbar>
        <div data-taskboard-search>{searchInput}</div>
        <div data-taskboard-assignee>{assigneeSelect}</div>
        <div ref={controlsRef} data-taskboard-controls data-scroll-edges>
          {filtered ? (
            <button
              type="button"
              onClick={onClearFilters}
              className={ui.buttonSecondaryClass}
              data-taskboard-clear
            >
              {tr("context.clearFilters", "Clear filters")}
            </button>
          ) : null}
          <div data-taskboard-filters>{filterButtons}</div>
          {hasArchivedTasks ? (
            <button
              type="button"
              aria-pressed={archivedExpanded}
              onClick={() => onArchivedExpandedChange(!archivedExpanded)}
              className={ui.chipBaseClass}
              data-taskboard-archive
            >
              {tr("context.showArchived", "Show archived")}
            </button>
          ) : null}
        </div>
        {actions}
      </div>
      {jump || syncing || matching ? (
        <div ref={jumpLayerRef} data-taskboard-jump-layer className="flex flex-col gap-2">
          {jump}
          {syncing || matching ? (
            <div className="flex flex-wrap items-center gap-x-3">
              {syncing}
              {matching}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
