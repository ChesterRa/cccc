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
import { GroupMeta } from "../../types";
import { GROUP_STATUS_LABEL_KEYS, getGroupStatusFromSource } from "../../utils/groupStatus";
import { classNames } from "../../utils/classNames";
import { GroupItemMenuTrigger } from "./GroupItemMenuTrigger";
import { useGroupMenu, type GroupMenuActionItem } from "./useGroupMenu";
import { GroupPendingIndicator } from "../../features/pendingReplies/PendingIndicator";
import { usePendingGroupLabel } from "../../features/pendingReplies/usePendingGroupLabel";
import { useVoiceCallMarks } from "../../features/codexVoice/useVoiceCallTargetMarks";
import { VoiceCallTargetBadge } from "../../features/codexVoice/voiceCallMark";

interface GroupSidebarItemProps {
  group: GroupMeta;
  isActive: boolean;
  isCollapsed: boolean;
  isArchived?: boolean;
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
  onSelect: () => void;
  onWarm?: () => void;
}

export function GroupSidebarItem({
  group,
  isActive,
  isCollapsed,
  isArchived = false,
  menuActionLabel,
  menuAriaLabel,
  onMenuAction,
  runActions,
  trailingActions,
  connectionsLabel,
  connection,
  onOpenConnections,
  onSelect,
  onWarm,
}: GroupSidebarItemProps) {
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
  const { t } = useTranslation("layout");
  const status = getGroupStatusFromSource(group);
  const groupTitle = group.title || gid;
  // The realtime voice is talking to a member of this Group: the same mark as the member's tile.
  const inVoiceCall = useVoiceCallMarks(gid);
  const inVoiceCallLabel = inVoiceCall ? t("chat:voiceCall.inCall") : "";
  const rowTitle = [
    formatSidebarGroupTooltip(groupTitle, t(GROUP_STATUS_LABEL_KEYS[status.key])),
    inVoiceCallLabel,
  ]
    .filter(Boolean)
    .join(" · ");
  const subline = sidebarGroupSubline(group, t);

  if (isCollapsed) {
    const initial = groupTitle.charAt(0).toUpperCase();
    return (
      <button
        data-sidebar-group-row="collapsed"
        data-sidebar-group-status={status.key}
        className={classNames(
          "w-11 h-11 rounded-xl flex items-center justify-center transition-all relative",
          isActive ? "glass-group-item-active" : "glass-group-item",
        )}
        onClick={onSelect}
        onMouseEnter={onWarm}
        onFocus={onWarm}
        title={rowTitle}
        aria-label={[collapsedLabel, inVoiceCallLabel].filter(Boolean).join(" · ")}
      >
        {isActive && (
          <span className="absolute left-0 top-3 bottom-3 w-0.75 rounded-r bg-[rgb(35,36,37)] dark:bg-white animate-in slide-in-from-left-1 duration-200" />
        )}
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
        {inVoiceCall ? (
          <VoiceCallTargetBadge
            small
            label={inVoiceCallLabel}
            className="absolute bottom-0.5 right-0.5"
          />
        ) : null}
        <GroupPendingIndicator groupId={gid} collapsed />
      </button>
    );
  }

  return (
    <div className="group/item relative">
      <div
        data-sidebar-group-row=""
        data-sidebar-group-status={status.key}
        className={classNames(
          groupSidebarRowClass,
          isActive ? "glass-group-item-active" : "glass-group-item",
          isArchived && !isActive && "opacity-90",
        )}
        onContextMenu={menu.onContextMenu}
      >
        <button
          type="button"
          role="button"
          aria-current={isActive ? "page" : undefined}
          title={rowTitle}
          className={groupSidebarButtonClass}
          onClick={onSelect}
          onKeyDown={menu.onKeyDown}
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
              {inVoiceCall ? <VoiceCallTargetBadge label={inVoiceCallLabel} /> : null}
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
