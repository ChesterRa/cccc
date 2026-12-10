import { useTranslation } from "react-i18next";
import {
  formatSidebarGroupTooltip,
  groupSidebarButtonClass,
  groupSidebarRowClass,
  sidebarGroupSubline,
} from "./groupSidebarModel";
import { GroupArchiveIcon, GroupArchiveRestoreIcon } from "../Icons";
import { useGroupConnectionMenuItem } from "../../features/connect/groupConnectionMenuItem";
import type { GroupConnectionCount } from "../../features/connect/protocol";
import { useCallback } from "react";
import { useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { GroupMeta } from "../../types";
import { classNames } from "../../utils/classNames";
import { GROUP_STATUS_LABEL_KEYS, getGroupStatusFromSource } from "../../utils/groupStatus";
import { useGroupMenu, type GroupMenuActionItem } from "./useGroupMenu";
import { GroupItemMenuTrigger } from "./GroupItemMenuTrigger";
import { GroupPendingIndicator } from "../../features/pendingReplies/PendingIndicator";
import { usePendingGroupLabel } from "../../features/pendingReplies/usePendingGroupLabel";
import { useVoiceCallMarks } from "../../features/codexVoice/useVoiceCallTargetMarks";
import { VoiceCallTargetBadge } from "../../features/codexVoice/voiceCallMark";

interface SortableGroupItemProps {
  group: GroupMeta;
  isActive: boolean;
  isDark: boolean;
  isCollapsed: boolean;
  isArchived?: boolean;
  dragDisabled?: boolean;
  menuActionLabel?: string;
  menuAriaLabel?: string;
  onMenuAction?: () => void;
  /** Launch/pause/stop entries for this group; listed before the other actions. */
  runActions?: GroupMenuActionItem[];
  /** Destructive entries for this group; listed after the other actions. */
  trailingActions?: GroupMenuActionItem[];
  connectionsLabel?: string;
  connection?: GroupConnectionCount;
  onOpenConnections?: () => void;
  /** Move this group one place up (-1) or down (1) in its section. */
  onMoveBy?: (delta: -1 | 1) => void;
  onSelect: () => void;
  onWarm?: () => void;
}

export function SortableGroupItem({
  group,
  isActive,
  isDark: _isDark,
  isCollapsed,
  isArchived = false,
  dragDisabled = false,
  menuActionLabel,
  menuAriaLabel,
  onMenuAction,
  runActions,
  trailingActions,
  connectionsLabel,
  connection,
  onOpenConnections,
  onMoveBy,
  onSelect,
  onWarm,
}: SortableGroupItemProps) {
  const gid = String(group.group_id || "");
  const collapsedLabel = usePendingGroupLabel(gid, group.title || gid);
  const connectionItems = useGroupConnectionMenuItem(
    connectionsLabel,
    connection,
    onOpenConnections,
  );
  const menu = useGroupMenu(menuAriaLabel || menuActionLabel || "", [
    ...(runActions ?? []),
    ...connectionItems,
    ...(onMenuAction && menuActionLabel
      ? [
          {
            label: menuActionLabel,
            icon: isArchived ? (
              <GroupArchiveRestoreIcon size={15} />
            ) : (
              <GroupArchiveIcon size={15} />
            ),
            onClick: onMenuAction,
          },
        ]
      : []),
    ...(trailingActions ?? []),
  ]);

  const {
    attributes,
    listeners,
    setNodeRef,
    setActivatorNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: gid, disabled: dragDisabled });
  const style = { transform: CSS.Transform.toString(transform), transition };
  const { t } = useTranslation("layout");
  const status = getGroupStatusFromSource(group);
  const groupTitle = group.title || gid;
  const inVoiceCall = useVoiceCallMarks(gid);
  const inVoiceCallLabel = inVoiceCall ? t("chat:voiceCall.inCall") : "";
  const rowTitle = [
    formatSidebarGroupTooltip(groupTitle, t(GROUP_STATUS_LABEL_KEYS[status.key])),
    inVoiceCallLabel,
  ]
    .filter(Boolean)
    .join(" · ");
  const subline = sidebarGroupSubline(group, t);
  const setItemActivatorRef = useCallback(
    (node: HTMLElement | null) => {
      setActivatorNodeRef(node);
    },
    [setActivatorNodeRef],
  );
  // The row overrides dnd-kit's keyboard listener so Enter and Space keep
  // selecting the group. Reordering from the keyboard therefore needs its own
  // entry: Alt with an arrow moves the row one place without a pick-up phase.
  const keyboardReorder = !!onMoveBy && !dragDisabled;
  const handleItemKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    if (event.target !== event.currentTarget) return;
    if (keyboardReorder && event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      onMoveBy(event.key === "ArrowUp" ? -1 : 1);
      return;
    }
    if (menu.onKeyDown(event)) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onSelect();
    }
  };

  if (isCollapsed) {
    const initial = groupTitle.charAt(0).toUpperCase();
    return (
      <div ref={setNodeRef} style={style}>
        <button
          ref={setItemActivatorRef}
          {...attributes}
          {...listeners}
          data-sidebar-group-row="collapsed"
          data-sidebar-group-status={status.key}
          className={classNames(
            "w-11 h-11 rounded-xl flex items-center justify-center transition-all relative",
            !dragDisabled && "cursor-grab select-none active:cursor-grabbing",
            isDragging && "opacity-50 shadow-lg",
            isActive ? "glass-group-item-active" : "glass-group-item",
          )}
          onClick={onSelect}
          onContextMenu={menu.onContextMenu}
          onKeyDown={handleItemKeyDown}
          aria-keyshortcuts={keyboardReorder ? "Alt+ArrowUp Alt+ArrowDown" : undefined}
          onMouseEnter={onWarm}
          onFocus={onWarm}
          title={rowTitle}
          aria-label={[collapsedLabel, inVoiceCallLabel].filter(Boolean).join(" · ")}
        >
          <span
            data-sidebar-group-name=""
            className={classNames(
              "text-sm font-semibold",
              isActive
                ? "text-[rgb(35,36,37)] dark:text-white"
                : "text-[var(--color-text-secondary)]",
            )}
          >
            {initial}
          </span>
          {inVoiceCall && (
            <VoiceCallTargetBadge
              small
              label={inVoiceCallLabel}
              className="absolute bottom-0.5 right-0.5"
            />
          )}
          <GroupPendingIndicator groupId={gid} collapsed />
        </button>
        {menu.menu}
      </div>
    );
  }

  return (
    <div
      ref={setNodeRef}
      style={style}
      className={classNames("group/item relative", isDragging && "z-50")}
    >
      <div
        // The row itself is the drag activator. The explicit role, tabIndex
        // and onKeyDown below deliberately override what dnd-kit spreads
        // here: Enter/Space keep selecting the group, and Alt+Arrow moves it.
        // dnd-kit's own aria-roledescription and aria-describedby survive the
        // override, so the row still announces itself as sortable.
        data-sidebar-group-row=""
        data-sidebar-group-status={status.key}
        className={classNames(
          groupSidebarRowClass,
          // The removed grip carried select-none; the row now hosts the touch
          // long press instead, so it needs the same protection. Without it a
          // hold over the group title starts the browser's own text selection
          // or iOS callout, which competes with the drag it is meant to begin.
          "select-none [-webkit-touch-callout:none]",
          // Without a handle, the cursor is the only affordance left that
          // tells a mouse user the row can be dragged. `.glass-group-item`
          // sets `cursor: pointer` from an unlayered rule, which outranks a
          // plain utility no matter the order, so this has to be important.
          !dragDisabled && "!cursor-grab active:!cursor-grabbing",
          isDragging && "opacity-70 shadow-lg ring-2 ring-[rgb(143,163,187)]/24",
          isActive ? "glass-group-item-active" : "glass-group-item",
          isArchived && !isActive && "opacity-90",
        )}
        onContextMenu={menu.onContextMenu}
      >
        <button
          ref={setItemActivatorRef}
          {...attributes}
          {...listeners}
          type="button"
          role="button"
          aria-current={isActive ? "page" : undefined}
          aria-keyshortcuts={keyboardReorder ? "Alt+ArrowUp Alt+ArrowDown" : undefined}
          title={rowTitle}
          className={classNames(
            groupSidebarButtonClass,
            !dragDisabled && "!cursor-grab active:!cursor-grabbing",
          )}
          onClick={onSelect}
          onKeyDown={handleItemKeyDown}
          onMouseEnter={onWarm}
          onFocus={onWarm}
        >
          <div className="flex min-w-0 flex-1 flex-col items-start justify-center gap-0.5">
            <span className="flex max-w-full min-w-0 items-center gap-1.5">
              <span
                data-sidebar-group-name=""
                className={classNames(
                  "max-w-full truncate text-[0.9375rem] leading-[1.3333]",
                  isActive
                    ? "font-semibold text-[rgb(35,36,37)] dark:text-white"
                    : "font-normal text-[var(--color-text-primary)] group-hover/item:text-[var(--color-text-primary)]",
                )}
                title={rowTitle}
              >
                {groupTitle}
              </span>
              {inVoiceCall && <VoiceCallTargetBadge label={inVoiceCallLabel} />}
            </span>
            {subline && (
              <span
                data-sidebar-group-subline=""
                className="max-w-full truncate text-[0.6875rem] leading-[1.3]"
              >
                {subline}
              </span>
            )}
          </div>
          <span data-group-pending-slot="" className="ml-2 shrink-0 empty:hidden">
            <GroupPendingIndicator groupId={gid} />
          </span>
        </button>
        <div className="flex w-8 shrink-0 justify-end pointer-coarse:w-[44px]">
          {menu.available && (
            <GroupItemMenuTrigger
              touchTarget
              isActive={isActive}
              label={menuAriaLabel || menuActionLabel || connectionsLabel || ""}
              open={menu.open}
              onToggle={menu.toggle}
            />
          )}
        </div>
      </div>
      {menu.menu}
    </div>
  );
}
