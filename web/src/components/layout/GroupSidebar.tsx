import { useUIStore } from "../../stores/useUIStore";
import { useGroupStore } from "../../stores/useGroupStore";
import { GroupListNotice } from "../app/ConnectionNotice";
import { groupConnectionCount } from "../../features/connect/protocol";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { instanceName } from "../../features/connect/instanceName";
import { useTranslation } from "react-i18next";
import { GroupMeta } from "../../types";
import { classNames } from "../../utils/classNames";
import type { GroupControl } from "../../utils/groupControls";
import { groupRunMenuActions } from "./groupRunMenuActions";
import { getGroupStatusFromSource } from "../../utils/groupStatus";
import {
  CloseIcon,
  FolderIcon,
  ChevronDownIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  ClockIcon,
  GroupDeleteIcon,
  InboxIcon,
  PlusIcon,
} from "../Icons";
import { GroupSidebarSectionHeader } from "./GroupSidebarSectionHeader";
import { SidebarBrandName } from "./SidebarBrandName";
import { GroupSidebarItem } from "./GroupSidebarItem";
import { GroupSidebarSortableList } from "./GroupSidebarSortableList";
import { SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH } from "../../stores/useUIStore";
import { useBrandingStore } from "../../stores";
import { resolveThemeAwareLogoUrl } from "../../utils/branding";
import { Button } from "../ui/button";
import { IconButton } from "../ui/icon-button";
import { framedTouchIconKey } from "../ui/toolbarKey";
import {
  getSidebarReorderActivation,
  groupSidebarButtonClass,
  groupSidebarListClass,
  groupSidebarRowClass,
  groupSidebarScrollClass,
} from "./groupSidebarModel";
import { CodexVoiceCallSurface } from "../../features/codexVoice/CodexVoiceShellSurfaces";
import { voiceCallState } from "../../features/codexVoice/voiceCallView";
import { ChetDockEntry } from "./ChetDockEntry";
import { chetDim } from "../../features/chet/chetLifecycle";
import { VoiceDockZone } from "./VoiceDockZone";
import type { CodexVoiceShellState } from "../../features/codexVoice/useCodexVoiceShell";
import { SidebarResizeHandle } from "./SidebarResizeHandle";
import { ReleaseMarker } from "./ReleaseMarker";
import { SidebarMobileOverlay } from "./SidebarMobileOverlay";
import { ConnectSidebar } from "../../features/connect/ConnectSidebar";
import type { ConnectWorkbench } from "../../features/connect/useConnectWorkbench";

import { useVisiblePendingSummary } from "../../features/pendingReplies/useVisiblePendingSummary";
import {
  aggregatePendingIndicator,
  pendingIndicatorSummaryLabel,
} from "../../features/pendingReplies/indicator";
import { PendingIndicatorText } from "../../features/pendingReplies/PendingIndicator";
import { useModalA11y } from "../../hooks/useModalA11y";

export interface GroupSidebarProps {
  connect?: ConnectWorkbench;
  orderedGroups: GroupMeta[];
  archivedGroupIds: string[];
  selectedGroupId: string;
  isOpen: boolean;
  isCollapsed: boolean;
  sidebarWidth: number;
  isDark: boolean;
  readOnly?: boolean;
  codexVoice?: CodexVoiceShellState;
  /** Content on the sidebar's bottom edge while it is expanded, such as the host readings. */
  footer?: ReactNode;
  onSelectGroup: (groupId: string) => void;
  onWarmGroup?: (groupId: string) => void;
  onCreateGroup?: () => void;
  onClose: () => void;
  onToggleCollapse: () => void;
  onResizeWidth: (width: number) => void;
  onReorderSection: (section: "working" | "archived", fromIndex: number, toIndex: number) => void;
  onArchiveGroup: (groupId: string) => void;
  onRestoreGroup: (groupId: string) => void;
  onOpenGroupConnections?: (groupId: string) => void;
  /** Open a group's Automation settings from its menu; omitted for read-only viewers. */
  onOpenGroupAutomation?: (groupId: string) => void;
  /** The entry to the list of requests from every Group; shown where those requests are. */
  pendingInbox?: { active: boolean; onOpen: () => void };
  /** Launch/pause/stop a group from its menu; omitted for read-only viewers. */
  onControlGroup?: (groupId: string, control: GroupControl) => void;
  /** Delete a group from its menu; the handler owns the confirmation. */
  onDeleteGroup?: (groupId: string) => void;
}

export function GroupSidebar({
  connect,
  orderedGroups,
  archivedGroupIds,
  selectedGroupId,
  isOpen,
  isCollapsed,
  sidebarWidth,
  isDark,
  readOnly,
  codexVoice,
  footer,
  onSelectGroup,
  onWarmGroup,
  onCreateGroup,
  onClose,
  onToggleCollapse,
  onResizeWidth,
  onReorderSection,
  onArchiveGroup,
  onRestoreGroup,
  onOpenGroupConnections,
  onOpenGroupAutomation,
  onControlGroup,
  onDeleteGroup,
  pendingInbox,
}: GroupSidebarProps) {
  const { t } = useTranslation("layout");
  const groupsLoaded = useGroupStore((state) => state.groupsLoaded);
  const initialGroupsFailed = useGroupStore((state) => state.initialGroupsFailed);
  const notificationRetry = useUIStore((state) => state.notice?.retriesGroupList);
  const pending = useVisiblePendingSummary();
  const controlsBusy = useUIStore((state) => state.busy.startsWith("group-"));
  const branding = useBrandingStore((s) => s.branding);
  const logoSrc = resolveThemeAwareLogoUrl(branding.logo_icon_url, isDark);
  const isSmallScreen = useUIStore((state) => state.isSmallScreen);
  const drawerOpen = isSmallScreen && isOpen;
  const drawerCloseRef = useRef<HTMLButtonElement>(null);
  const { modalRef: sidebarRef } = useModalA11y<HTMLElement>(drawerOpen, onClose, {
    initialFocusRef: drawerCloseRef,
    preventReturnScroll: true,
  });
  const dragStateRef = useRef<{ startX: number; startWidth: number } | null>(null);
  const [isResizing, setIsResizing] = useState(false);
  const archivedSet = useMemo(() => new Set(archivedGroupIds), [archivedGroupIds]);
  const workingGroups = useMemo(
    () => orderedGroups.filter((g) => !archivedSet.has(String(g.group_id || "").trim())),
    [archivedSet, orderedGroups],
  );
  const archivedGroups = useMemo(
    () => orderedGroups.filter((g) => archivedSet.has(String(g.group_id || "").trim())),
    [archivedSet, orderedGroups],
  );
  const archivedPending = pending
    ? aggregatePendingIndicator(
        pending.summaries,
        archivedGroups.map((group) => group.group_id),
      )
    : null;
  const totalPending = pending
    ? aggregatePendingIndicator(
        pending.summaries,
        orderedGroups.map((group) => group.group_id),
      )
    : null;
  // Where the entry is offered, the total sits on it and nowhere else in the sidebar.
  const inboxEntry = pending && pendingInbox ? pendingInbox : null;
  const expandPending = inboxEntry ? null : totalPending;
  const collapsedGroups = useMemo(() => {
    if (!isCollapsed) return workingGroups;
    const selectedArchived = archivedGroups.find(
      (g) => String(g.group_id || "").trim() === String(selectedGroupId || "").trim(),
    );
    return selectedArchived ? [...workingGroups, selectedArchived] : workingGroups;
  }, [archivedGroups, isCollapsed, selectedGroupId, workingGroups]);
  const [archivedOpen, setArchivedOpen] = useState(
    () =>
      archivedGroups.some(
        (g) => String(g.group_id || "").trim() === String(selectedGroupId || "").trim(),
      ) ||
      (orderedGroups.length > 0 && workingGroups.length === 0 && archivedGroups.length > 0),
  );
  const selectedArchived = useMemo(
    () =>
      archivedGroups.some(
        (g) => String(g.group_id || "").trim() === String(selectedGroupId || "").trim(),
      ),
    [archivedGroups, selectedGroupId],
  );
  const autoArchivedOpen =
    selectedArchived ||
    (orderedGroups.length > 0 && workingGroups.length === 0 && archivedGroups.length > 0);
  const archivedPanelOpen = archivedOpen || autoArchivedOpen;

  useEffect(() => {
    if (!isResizing) return undefined;

    const handlePointerMove = (event: PointerEvent) => {
      const drag = dragStateRef.current;
      if (!drag) return;
      onResizeWidth(drag.startWidth + (event.clientX - drag.startX));
    };

    const finishResize = () => {
      dragStateRef.current = null;
      setIsResizing(false);
      document.body.style.removeProperty("cursor");
      document.body.style.removeProperty("user-select");
    };

    window.addEventListener("pointermove", handlePointerMove);
    window.addEventListener("pointerup", finishResize);
    window.addEventListener("pointercancel", finishResize);
    return () => {
      window.removeEventListener("pointermove", handlePointerMove);
      window.removeEventListener("pointerup", finishResize);
      window.removeEventListener("pointercancel", finishResize);
      finishResize();
    };
  }, [isResizing, onResizeWidth]);

  const handleResizeStart = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => {
      if (isCollapsed) return;
      event.preventDefault();
      event.stopPropagation();
      dragStateRef.current = {
        startX: event.clientX,
        startWidth: sidebarRef.current?.getBoundingClientRect().width || sidebarWidth,
      };
      setIsResizing(true);
      document.body.style.setProperty("cursor", "col-resize");
      document.body.style.setProperty("user-select", "none");
    },
    [isCollapsed, sidebarRef, sidebarWidth],
  );

  const runActionsFor = useCallback(
    (group: GroupMeta) => {
      if (readOnly) return [];
      const gid = String(group.group_id || "");
      const runActions = onControlGroup
        ? groupRunMenuActions(
            getGroupStatusFromSource(group).key,
            t,
            (control) => onControlGroup(gid, control),
            controlsBusy,
          )
        : [];
      // Automation schedules what the group runs, so it sits with the run controls.
      const automation = onOpenGroupAutomation
        ? [
            {
              label: t("groupAutomation"),
              icon: <ClockIcon size={15} />,
              section: "run",
              onClick: () => onOpenGroupAutomation(gid),
            },
          ]
        : [];
      return [...runActions, ...automation];
    },
    [onControlGroup, onOpenGroupAutomation, readOnly, t, controlsBusy],
  );

  const trailingActionsFor = useCallback(
    (group: GroupMeta) => {
      if (!onDeleteGroup || readOnly) return [];
      const gid = String(group.group_id || "");
      return [
        {
          label: t("deleteGroup"),
          disabled: controlsBusy,
          icon: <GroupDeleteIcon size={15} />,
          tone: "danger" as const,
          section: "danger",
          onClick: () => onDeleteGroup(gid),
        },
      ];
    },
    [onDeleteGroup, readOnly, t, controlsBusy],
  );

  const renderGroupList = useCallback(
    (groups: GroupMeta[], section: "working" | "archived") => {
      const isArchivedSection = section === "archived";
      const menuActionLabel = isArchivedSection ? t("restoreGroup") : t("archiveGroup");
      const handleMenuAction = (gid: string) => {
        if (isArchivedSection) {
          onRestoreGroup(gid);
          return;
        }
        setArchivedOpen(true);
        onArchiveGroup(gid);
      };
      if (getSidebarReorderActivation({ isCollapsed, readOnly }) !== "disabled") {
        return (
          <GroupSidebarSortableList
            groups={groups}
            section={section}
            selectedGroupId={selectedGroupId}
            isDark={isDark}
            isCollapsed={false}
            readOnly={readOnly}
            menuActionLabel={menuActionLabel}
            connectionsLabel={t("groupConnections.title")}
            onOpenConnections={onOpenGroupConnections}
            connectionSummary={connect?.groupConnections}
            menuAriaLabel={t("groupActions")}
            reorderInstructions={t("reorderWithKeyboard")}
            onMenuAction={handleMenuAction}
            runActionsFor={runActionsFor}
            trailingActionsFor={trailingActionsFor}
            onReorderSection={onReorderSection}
            onSelectGroup={onSelectGroup}
            onWarmGroup={onWarmGroup}
            onClose={onClose}
          />
        );
      }
      return (
        <div className={groupSidebarListClass(isCollapsed)}>
          {groups.map((g) => {
            const gid = String(g.group_id || "");
            return (
              <GroupSidebarItem
                key={gid}
                group={g}
                isActive={gid === selectedGroupId}
                isCollapsed={isCollapsed}
                isArchived={isArchivedSection}
                connectionsLabel={t("groupConnections.title")}
                connection={groupConnectionCount(connect?.groupConnections, gid)}
                onOpenConnections={
                  onOpenGroupConnections ? () => onOpenGroupConnections(gid) : undefined
                }
                menuActionLabel={isCollapsed ? undefined : menuActionLabel}
                menuAriaLabel={isCollapsed ? undefined : `${t("groupActions")} · ${g.title || gid}`}
                onMenuAction={isCollapsed ? undefined : () => handleMenuAction(gid)}
                runActions={isCollapsed ? undefined : runActionsFor(g)}
                trailingActions={isCollapsed ? undefined : trailingActionsFor(g)}
                onSelect={() => {
                  onSelectGroup(gid);
                  if (window.matchMedia("(max-width: 767px)").matches) onClose();
                }}
                onWarm={gid === selectedGroupId ? undefined : () => onWarmGroup?.(gid)}
              />
            );
          })}
        </div>
      );
    },
    [
      isCollapsed,
      isDark,
      onArchiveGroup,
      onClose,
      onReorderSection,
      onRestoreGroup,
      onOpenGroupConnections,
      connect?.groupConnections,
      onSelectGroup,
      onWarmGroup,
      readOnly,
      runActionsFor,
      selectedGroupId,
      t,
      trailingActionsFor,
    ],
  );

  const closeOnPhone = () => {
    if (window.matchMedia("(max-width: 767px)").matches) onClose();
  };

  return (
    <>
      <aside
        ref={sidebarRef}
        role={drawerOpen ? "dialog" : undefined}
        aria-modal={drawerOpen || undefined}
        aria-label={drawerOpen ? t("workingGroups") : undefined}
        inert={(isSmallScreen && !isOpen) || undefined}
        className={classNames(
          "h-full min-h-0 flex flex-col glass-sidebar",
          "fixed inset-y-0 left-0 z-50 md:relative md:inset-auto md:z-40",
          isCollapsed ? "w-[60px]" : "w-[min(85vw,320px)] md:w-[var(--sidebar-width)]",
          isOpen ? "translate-x-0" : "-translate-x-full",
          "md:translate-x-0",
        )}
      >
        {/* Header */}
        <div className="flex h-14 min-h-[44px] shrink-0 items-center md:h-11 md:min-h-0 [@media(pointer:coarse)]:min-h-[44px] border-b border-[var(--glass-border-subtle)] px-3">
          <div
            className={classNames(
              "@container/brand flex w-full items-center gap-1.5",
              isCollapsed ? "justify-center" : "justify-between",
            )}
          >
            <div
              className={classNames(
                "flex min-w-0 flex-1 items-center",
                isCollapsed ? "" : "gap-3 @max-[13rem]/brand:gap-2",
              )}
            >
              <div
                className={classNames(
                  "flex items-center justify-center overflow-hidden rounded-xl bg-transparent",
                  "w-8 h-8 shrink-0",
                  "text-[rgb(35,36,37)] dark:text-white",
                )}
              >
                <img
                  src={logoSrc}
                  alt={`${branding.product_name} logo`}
                  className={classNames("object-contain", isCollapsed ? "w-6 h-6" : "h-7 w-7")}
                />
              </div>
              {!isCollapsed && (
                <SidebarBrandName
                  productName={branding.product_name}
                  instanceLabel={
                    connect?.ownInstance
                      ? instanceName(connect.ownInstance, connect.instances)
                      : undefined
                  }
                  instanceOrigin={connect?.ownInstance?.public_origin}
                />
              )}
            </div>

            {!isCollapsed && !readOnly && onCreateGroup && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="h-[44px] min-h-[44px] shrink-0 gap-1 px-2 py-0 text-[0.8125rem] md:h-8 md:min-h-8"
                onClick={onCreateGroup}
                title={t("createNewGroup")}
                aria-label={t("createNewGroup")}
              >
                <PlusIcon size={14} aria-hidden="true" />
                {/* Fold the text label on narrow headers so the full brand name fits at 200 px;
                    title and aria-label keep the button named, matching the collapsed rail. */}
                <span className="@max-[13rem]/brand:hidden">{t("newGroup")}</span>
              </Button>
            )}

            {!isCollapsed && (
              <div className="flex shrink-0 items-center gap-2">
                {/* Collapse button - desktop only */}
                <IconButton
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="hidden text-[var(--color-text-tertiary)] md:inline-flex"
                  onClick={onToggleCollapse}
                  label={t("collapseSidebar")}
                >
                  <ChevronLeftIcon size={16} />
                </IconButton>
                {/* Close button - mobile only, the same framed key as the Chet row's keys */}
                <IconButton
                  ref={drawerCloseRef}
                  type="button"
                  variant="secondary"
                  size="sm"
                  className={`text-[var(--color-text-primary)] md:hidden ${framedTouchIconKey}`}
                  onClick={onClose}
                  label={t("closeSidebar")}
                >
                  <CloseIcon size={18} />
                </IconButton>
              </div>
            )}
          </div>
        </div>

        {/* Collapsed: expand button and new button */}
        {isCollapsed && (
          <div className="p-2 flex flex-col items-center gap-2">
            <IconButton
              type="button"
              variant="secondary"
              size="touch"
              className="relative text-[var(--color-text-primary)]"
              onClick={onToggleCollapse}
              label={
                expandPending
                  ? `${t("expandSidebar")} · ${pendingIndicatorSummaryLabel(t, expandPending)}`
                  : t("expandSidebar")
              }
            >
              <ChevronRightIcon size={18} />
              {expandPending && (
                <span className="absolute -right-1 -top-1">
                  <PendingIndicatorText indicator={expandPending} />
                </span>
              )}
            </IconButton>
            {inboxEntry ? (
              <IconButton
                type="button"
                variant={inboxEntry.active ? "secondary" : "ghost"}
                size="touch"
                className="relative text-[var(--color-text-primary)]"
                aria-current={inboxEntry.active ? "page" : undefined}
                data-sidebar-pending-inbox="collapsed"
                onClick={inboxEntry.onOpen}
                label={
                  totalPending
                    ? `${t("pendingInbox")} · ${pendingIndicatorSummaryLabel(t, totalPending)}`
                    : t("pendingInbox")
                }
              >
                <InboxIcon size={18} />
                {totalPending && (
                  <span className="absolute -right-1 -top-1">
                    <PendingIndicatorText indicator={totalPending} />
                  </span>
                )}
              </IconButton>
            ) : null}
            {!readOnly && onCreateGroup && (
              <IconButton
                type="button"
                size="touch"
                onClick={onCreateGroup}
                label={t("createNewGroup")}
              >
                <PlusIcon size={18} />
              </IconButton>
            )}
          </div>
        )}

        {!isCollapsed && inboxEntry ? (
          <div className="px-2 pt-2">
            <div
              data-sidebar-pending-inbox=""
              className={classNames(
                groupSidebarRowClass,
                inboxEntry.active ? "glass-group-item-active" : "glass-group-item",
              )}
            >
              <button
                type="button"
                aria-current={inboxEntry.active ? "page" : undefined}
                className={classNames(groupSidebarButtonClass, "gap-2")}
                onClick={inboxEntry.onOpen}
              >
                <InboxIcon size={16} className="shrink-0 text-[var(--color-text-secondary)]" />
                <span
                  className={classNames(
                    "min-w-0 truncate text-[0.9375rem] leading-[1.3333]",
                    inboxEntry.active
                      ? "font-semibold text-[rgb(35,36,37)] dark:text-white"
                      : "font-normal text-[var(--color-text-primary)]",
                  )}
                >
                  {t("pendingInbox")}
                </span>
              </button>
              {totalPending ? (
                <div className="flex shrink-0 items-center justify-end pr-1">
                  <PendingIndicatorText indicator={totalPending} />
                </div>
              ) : null}
            </div>
          </div>
        ) : null}

        {/* Group list */}
        {!isCollapsed && <GroupSidebarSectionHeader />}
        <div className={groupSidebarScrollClass(isCollapsed)}>
          {renderGroupList(isCollapsed ? collapsedGroups : workingGroups, "working")}

          {!isCollapsed && archivedGroups.length > 0 && (
            <div className="mt-2">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="w-full justify-between px-2 text-[var(--color-text-primary)]"
                onClick={() => setArchivedOpen((prev) => !prev)}
                aria-expanded={archivedPanelOpen}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <span className="text-xs font-medium text-[var(--color-text-tertiary)]">
                    {t("archivedGroups")}
                  </span>
                  <span className="px-2 py-0.5 rounded-full text-xs font-semibold bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)]">
                    {archivedGroups.length}
                  </span>
                  {archivedPending && <PendingIndicatorText indicator={archivedPending} />}
                </div>
                <ChevronDownIcon
                  size={16}
                  className={classNames(
                    "transition-transform",
                    archivedPanelOpen ? "rotate-180" : "",
                  )}
                />
              </Button>
              {archivedPanelOpen && (
                <div className="mt-2">{renderGroupList(archivedGroups, "archived")}</div>
              )}
            </div>
          )}

          {!isCollapsed &&
            !groupsLoaded &&
            !notificationRetry &&
            (initialGroupsFailed ? (
              <GroupListNotice />
            ) : (
              <p
                role="status"
                className="p-6 text-center text-xs text-[var(--color-text-tertiary)]"
              >
                {t("common:loading")}
              </p>
            ))}
          {!orderedGroups.length && !isCollapsed && groupsLoaded && (
            <div className="p-6 text-center">
              <div
                className={classNames(
                  "w-16 h-16 mx-auto mb-4 rounded-2xl flex items-center justify-center glass-card",
                  "text-[var(--color-text-tertiary)]",
                )}
              >
                <FolderIcon size={32} />
              </div>
              <div className="text-sm mb-2 font-medium text-[var(--color-text-secondary)]">
                {t("noGroupsYet")}
              </div>
              <div className="text-xs mb-5 max-w-[200px] mx-auto leading-relaxed text-[var(--color-text-tertiary)]">
                {t("noGroupsDescription")}
              </div>
              {!readOnly && onCreateGroup && (
                <Button
                  type="button"
                  className="w-full whitespace-normal"
                  onClick={onCreateGroup}
                  data-create-first-group
                >
                  {t("createFirstGroup")}
                </Button>
              )}
            </div>
          )}
        </div>

        {connect ? (
          <ConnectSidebar workbench={connect} collapsed={isCollapsed} onSelected={closeOnPhone} />
        ) : null}

        {!readOnly && codexVoice ? (
          <SidebarToolRow voice={codexVoice} collapsed={isCollapsed} isDark={isDark} />
        ) : null}

        {readOnly ? null : <ReleaseMarker collapsed={isCollapsed} onOpen={closeOnPhone} />}

        {/* System readings sit on the bottom edge, below the controls. */}
        {!isCollapsed ? footer : null}

        {!isCollapsed && (
          <SidebarResizeHandle
            width={sidebarWidth}
            min={SIDEBAR_MIN_WIDTH}
            max={SIDEBAR_MAX_WIDTH}
            resizing={isResizing}
            label={t("resizeSidebar")}
            onPointerDown={handleResizeStart}
          />
        )}
      </aside>

      <SidebarMobileOverlay open={drawerOpen} onClose={onClose} />
    </>
  );
}

/**
 * The sidebar's bottom tool row: Chet on the left, the realtime voice on the right, each with its
 * own state. During a call Chet gives its width to the call card. On phones the voice's entry is
 * the key beside the menu, so the drawer shows Chet alone.
 */
function SidebarToolRow({
  voice,
  collapsed,
  isDark,
}: {
  voice: CodexVoiceShellState;
  collapsed: boolean;
  isDark: boolean;
}) {
  const isSmallScreen = useUIStore((state) => state.isSmallScreen);
  const controller = voice.controller;
  const callShown = controller.isEngaged || voiceCallState(controller) === "failed";
  const togglePanel = () => (voice.callPanelOpen ? voice.closeCallPanel() : voice.openCallPanel());
  // Chet's entry stays live beside its open panel, so like the voice entry it closes it again.
  const toggleChet = () => (voice.detailsOpen ? voice.closeDetails() : voice.openDetails());
  const chet = (compact: boolean, half = false) => (
    <ChetDockEntry
      controller={controller}
      chetWorking={voice.chet.working}
      chetAttention={Boolean(voice.chet.status?.start_problem)}
      chetUnread={voice.chet.unread}
      chetDim={chetDim(voice.chet.lifecycle)}
      compact={compact}
      half={half}
      onOpen={toggleChet}
    />
  );
  if (isSmallScreen) {
    return (
      <div className="flex h-16 shrink-0 items-center border-t border-[var(--glass-border-subtle)] bg-[var(--color-sidebar-bg)] px-2">
        {chet(false)}
      </div>
    );
  }
  return (
    <CodexVoiceCallSurface voice={voice} isDark={isDark} presentation="anchored">
      {collapsed ? (
        <div
          className="flex shrink-0 flex-col items-center gap-1.5 border-t border-[var(--glass-border-subtle)] px-2 py-2"
          data-sidebar-tool-row="collapsed"
        >
          {chet(true)}
          <VoiceDockZone controller={controller} variant="collapsed" onOpenPanel={togglePanel} />
        </div>
      ) : (
        <div
          // The right padding keeps the voice entry clear of the sidebar's resize handle, which
          // reaches 8px into the row; the divider gets the approved sample's 4px on each side.
          // Idle, two equal columns keep the divider in the middle whatever padding each entry
          // has; during a call Chet keeps its head and the call card takes the rest.
          className={classNames(
            "@container/tool-row h-16 shrink-0 items-center gap-1 border-t border-[var(--glass-border-subtle)] pl-2 pr-2.5",
            callShown ? "flex" : "grid grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)]",
          )}
          data-sidebar-tool-row="row"
        >
          {chet(callShown, !callShown)}
          {/* Two entries side by side, not one with an attached action. */}
          <span
            aria-hidden="true"
            data-sidebar-tool-divider
            className="h-6 w-px flex-none bg-[var(--glass-border-subtle)]"
          />
          <VoiceDockZone controller={controller} variant="row" onOpenPanel={togglePanel} />
        </div>
      )}
    </CodexVoiceCallSurface>
  );
}
