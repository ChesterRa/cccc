import { useUIStore } from "../../stores/useUIStore";
import { useGroupStore } from "../../stores/useGroupStore";
import { useModalStore } from "../../stores/useModalStore";
import { type ReactNode, type Ref } from "react";
import { useTranslation } from "react-i18next";
import { GROUP_STATUS_LABEL_KEYS, getSelectedGroupStatus } from "../../utils/groupStatus";
import { GroupDoc, GroupRuntimeStatus, TextScale, Theme } from "../../types";
import {
  ChevronDownIcon,
  ClipboardIcon,
  EditIcon,
  InboxIcon,
  SearchIcon,
  MoreIcon,
} from "../Icons";
import { IconButton } from "../ui/icon-button";
import { GroupStatusIndicator } from "./GroupStatusIndicator";
import { useSseErrorDetailText } from "../../hooks/useSseErrorDetailText";
import { groupRunMenuActions } from "./groupRunMenuActions";
import { useGroupMenu } from "./useGroupMenu";
import type { GroupControl } from "../../utils/groupControls";
import { AppSettingsMenu } from "./AppSettingsMenu";
import { usePendingTotal } from "../../features/pendingReplies/useVisiblePendingSummary";
import { PendingIndicatorText } from "../../features/pendingReplies/PendingIndicator";
import { MobileSidebarKey } from "./MobileSidebarKey";

export interface AppHeaderProps {
  theme: Theme;
  textScale: TextScale;
  onThemeChange: (theme: Theme) => void;
  onTextScaleChange: (scale: TextScale) => void;
  webReadOnly?: boolean;
  selectedGroupId: string;
  groupDoc: GroupDoc | null;
  selectedGroupRunning: boolean | null;
  selectedGroupRuntimeStatus: GroupRuntimeStatus | null;
  sseStatus: "connected" | "connecting" | "disconnected";
  onOpenSidebar: () => void;
  onOpenPendingInbox?: () => void;
  onOpenGroupEdit?: () => void;
  onOpenSearch: () => void;
  /** Search is open over the messages on a desktop; the button then reads as pressed. */
  searchOpen?: boolean;
  onOpenContext: () => void;
  /** Opens the Group run menu from the status badge; absent when the viewer cannot control Groups. */
  onControlGroup?: (groupId: string, control: GroupControl) => void;
  onOpenSettings: () => void;
  canAccessAccount: boolean;
  accountLabel?: string | null;
  onOpenAccount: () => void;
  onOpenPhoneAccess: () => void;
  onOpenMobileMenu: () => void;
  /** This viewer may read the CCCC host, so the appearance choices offer the status bar. */
  hostStatusAllowed?: boolean;
  workControlsRef?: Ref<HTMLDivElement>;
  sidePanelControlsRef?: Ref<HTMLDivElement>;
  mobileReadingHidden?: boolean;
  mobileReadingOverlay?: boolean;
  /** The realtime voice's key on phones, in the same place on every page. */
  voiceKey?: ReactNode;
  chetAttention?: boolean;
}

export function AppHeader({
  theme,
  textScale,
  onThemeChange,
  onTextScaleChange,
  webReadOnly,
  selectedGroupId,
  groupDoc,
  selectedGroupRunning,
  selectedGroupRuntimeStatus,
  onOpenSidebar,
  onOpenPendingInbox,
  onOpenGroupEdit,
  onOpenSearch,
  searchOpen = false,
  onOpenContext,
  onControlGroup,
  onOpenSettings,
  canAccessAccount,
  accountLabel,
  onOpenAccount,
  onOpenPhoneAccess,
  onOpenMobileMenu,
  hostStatusAllowed = false,
  sseStatus,
  workControlsRef,
  sidePanelControlsRef,
  mobileReadingHidden = false,
  mobileReadingOverlay = false,
  voiceKey,
  chetAttention,
}: AppHeaderProps) {
  const { t } = useTranslation("layout");
  const presentationAttention = useModalStore((state) =>
    selectedGroupId
      ? Object.keys(state.presentationAttention[selectedGroupId] || {}).length > 0
      : false,
  );
  const totalPending = usePendingTotal();
  const controlsBusy = useUIStore((state) => state.busy.startsWith("group-"));
  const isSmallScreen = useUIStore((state) => state.isSmallScreen);
  const groupsLoaded = useGroupStore((state) => state.groupsLoaded);
  const groupTitle = groupDoc?.title || selectedGroupId || (groupsLoaded ? t("selectGroup") : "");
  const canEditGroup = !!selectedGroupId && !webReadOnly && !!onOpenGroupEdit;
  const selectedStatus = selectedGroupId
    ? getSelectedGroupStatus(selectedGroupRunning, selectedGroupRuntimeStatus, groupDoc?.state)
    : null;
  const runLabel = selectedStatus
    ? t("groupRun.control", {
        group: groupTitle,
        state: t(GROUP_STATUS_LABEL_KEYS[selectedStatus.key]),
      })
    : "";
  const sseErrorDetail = useSseErrorDetailText();
  const statusControlLabel =
    sseStatus === "connected"
      ? runLabel
      : `${runLabel} · ${t(sseStatus === "connecting" ? "reconnecting" : "disconnected")}${sseErrorDetail ? ` · ${sseErrorDetail}` : ""}. ${t("connectionInterruptedHint")}`;
  const runMenu = useGroupMenu(
    runLabel,
    selectedStatus && onControlGroup && !webReadOnly
      ? groupRunMenuActions(
          selectedStatus.key,
          t,
          (control) => onControlGroup(selectedGroupId, control),
          controlsBusy,
        )
      : [],
  );
  const workShortcuts = (
    <div
      className="hidden min-w-0 flex-1 basis-0 items-center justify-end @min-[760px]/group-header:flex"
      data-group-work-shortcuts-host
    >
      {!webReadOnly && (
        <div
          className="flex shrink-0 items-center gap-0.5 border-r border-[var(--glass-border-subtle)] pr-2"
          data-group-work-shortcuts
        >
          <IconButton
            type="button"
            variant="ghost"
            size="sm"
            onClick={onOpenSearch}
            disabled={!selectedGroupId}
            aria-pressed={searchOpen}
            className={
              searchOpen
                ? "text-[var(--color-text-primary)]"
                : "text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
            }
            label={t("searchMessages")}
            data-message-search-trigger
          >
            <SearchIcon size={18} strokeWidth={1.25} />
          </IconButton>
          <IconButton
            type="button"
            variant="ghost"
            size="sm"
            onClick={onOpenContext}
            disabled={!selectedGroupId}
            className="text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
            label={t("context")}
          >
            <ClipboardIcon size={18} strokeWidth={1.25} />
          </IconButton>
        </div>
      )}
    </div>
  );
  return (
    <header
      className={`@container/group-header fixed inset-x-0 top-[var(--app-mobile-header-top)] z-20 flex h-[var(--app-mobile-header-height)] shrink-0 items-center px-[12px] pt-[var(--app-mobile-header-inset)] glass-header transition-transform duration-150 motion-reduce:transition-none md:relative md:inset-auto md:h-11 md:px-3 md:pt-0 ${mobileReadingHidden ? "pointer-events-none" : ""}`}
      inert={mobileReadingHidden || undefined}
      aria-hidden={mobileReadingHidden || undefined}
      data-app-header
      data-mobile-reading-hidden={mobileReadingHidden || undefined}
      style={
        isSmallScreen || mobileReadingOverlay
          ? {
              backgroundColor: "var(--color-bg-primary)",
              backgroundImage: "linear-gradient(var(--color-chat-bg), var(--color-chat-bg))",
              borderBottom: "1px solid var(--glass-border-subtle)",
            }
          : undefined
      }
    >
      <div
        className="@container/group-work-header flex min-w-0 flex-1 items-center gap-1 md:gap-2 md:pr-3"
        data-group-header-work
      >
        <div
          className="@container/group-identity flex min-w-0 flex-1 basis-0 items-center gap-1 md:gap-2"
          data-group-header-identity
        >
          {onOpenPendingInbox ? (
            <button
              type="button"
              className="inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center gap-1 rounded-lg px-1 text-sm text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
              onClick={onOpenPendingInbox}
              title={t("pendingInbox")}
            >
              <InboxIcon size={16} aria-hidden="true" />
              <span className="sr-only @min-[25rem]/group-identity:not-sr-only">
                {t("pendingInbox")}
              </span>
              {totalPending && <PendingIndicatorText indicator={totalPending} />}
            </button>
          ) : (
            <MobileSidebarKey
              onOpenSidebar={onOpenSidebar}
              pending={totalPending}
              chetAttention={chetAttention}
            />
          )}
          {!webReadOnly && voiceKey}
          <div className="min-w-0">
            <h1
              className="min-w-0 truncate text-base font-semibold leading-tight text-[var(--color-text-primary)]"
              title={groupTitle}
              data-group-title
            >
              {groupTitle}
            </h1>
          </div>
          {canEditGroup && (
            <IconButton
              type="button"
              variant="ghost"
              size="sm"
              className="hidden shrink-0 text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)] @min-[480px]/group-work-header:inline-flex"
              label={t("editGroup")}
              aria-haspopup="dialog"
              data-group-title-edit
              onClick={onOpenGroupEdit}
            >
              <EditIcon size={18} strokeWidth={1.25} />
            </IconButton>
          )}
          {selectedStatus && (
            <span className="inline-flex shrink-0">
              {runMenu.available ? (
                <button
                  type="button"
                  data-group-run-controls
                  data-group-run-control={selectedGroupId}
                  aria-label={statusControlLabel}
                  title={statusControlLabel}
                  className={`inline-flex min-h-8 min-w-8 items-center justify-center rounded-full pointer-coarse:min-h-[44px] pointer-coarse:min-w-[44px] md:pointer-coarse:min-h-10 md:pointer-coarse:min-w-10 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-text-secondary)] relative`}
                  aria-haspopup="menu"
                  aria-expanded={runMenu.open}
                  onClick={(event) => runMenu.toggle(event.currentTarget)}
                  onKeyDown={(event) => {
                    if (!runMenu.open && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
                      event.preventDefault();
                      runMenu.toggle(event.currentTarget);
                    } else runMenu.onKeyDown(event);
                  }}
                >
                  {/* The state symbol shows alone; the word stays in the tooltip. Its
                      frame and ▾ stay at every width: a bare ▶ reads as a play key. */}
                  <GroupStatusIndicator
                    status={selectedStatus}
                    connectionStatus={sseStatus}
                    variant="badge"
                    className="min-h-8 min-w-8 justify-center pointer-coarse:min-h-[44px] pointer-coarse:min-w-[44px] md:pointer-coarse:min-h-10 md:pointer-coarse:min-w-10 [&>span:last-child]:hidden cursor-pointer transition-colors hover:text-[var(--color-text-primary)] pr-6"
                  />
                  <ChevronDownIcon
                    size={13}
                    aria-hidden="true"
                    className="pointer-events-none absolute right-2 text-[var(--color-text-tertiary)]"
                  />
                </button>
              ) : (
                <GroupStatusIndicator
                  status={selectedStatus}
                  connectionStatus={sseStatus}
                  variant="badge"
                />
              )}
            </span>
          )}
          {runMenu.menu}
        </div>

        <div
          ref={workControlsRef}
          className="flex shrink-0 items-center gap-1"
          data-group-work-controls-host
        />
        {!isSmallScreen ? (
          // The tools take the right half, as wide as the identity on the left, so the
          // view switch between them stays centred. A narrow header shows one toggle
          // instead of the switch: nothing to centre, so the Group name gets the room.
          <div
            className="flex min-w-0 flex-1 basis-0 items-center justify-end gap-2 @max-[600px]/group-work-header:flex-none"
            data-lcd-header-end
          >
            {workShortcuts}
          </div>
        ) : (
          workShortcuts
        )}
      </div>
      <div
        className="flex shrink-0 items-center justify-end gap-1 md:gap-2 md:min-w-[max(7.5rem,calc(var(--group-side-panel-width,0px)-1rem+4px))]"
        data-group-header-resources
      >
        <div
          ref={sidePanelControlsRef}
          className="flex shrink-0 items-center gap-0.5"
          data-group-side-panel-controls-host
        />
        {!webReadOnly && (
          <>
            <div className="hidden shrink-0 border-l border-[var(--glass-border-subtle)] pl-2 @min-[760px]/group-header:block">
              <AppSettingsMenu
                key={selectedGroupId}
                theme={theme}
                textScale={textScale}
                onThemeChange={onThemeChange}
                onTextScaleChange={onTextScaleChange}
                canAccessAccount={canAccessAccount}
                accountLabel={accountLabel}
                canOpenSettings={Boolean(selectedGroupId) || canAccessAccount}
                onOpenAccount={onOpenAccount}
                onOpenPhoneAccess={onOpenPhoneAccess}
                onOpenSettings={onOpenSettings}
                statusBarChoices={hostStatusAllowed}
              />
            </div>
            <IconButton
              type="button"
              variant="ghost"
              className="relative shrink-0 max-md:h-[44px] max-md:w-[44px] text-[var(--color-text-secondary)] @min-[760px]/group-header:hidden"
              onClick={onOpenMobileMenu}
              label={t("menu")}
              data-group-header-menu
            >
              <MoreIcon size={18} />
              {/* Below 440 px the Presentation key lives in this menu, so its mark does too. */}
              {presentationAttention && voiceKey ? (
                <span
                  data-status-dot="active"
                  className="absolute right-1.5 top-1.5 h-2 w-2 rounded-full bg-cyan-500 min-[440px]:hidden dark:bg-cyan-200"
                  aria-hidden="true"
                />
              ) : null}
            </IconButton>
          </>
        )}
      </div>
    </header>
  );
}
