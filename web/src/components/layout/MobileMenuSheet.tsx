import "./MobileMenuSheet.css";
import { useTranslation } from "react-i18next";
import { GroupDoc, TextScale, Theme } from "../../types";
import { getGroupStatusFromSource } from "../../utils/groupStatus";
import { classNames } from "../../utils/classNames";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useScrimEntry } from "../ui/useScrimEntry";
import { AppearancePreferences } from "./AppearancePreferences";
import {
  SearchIcon,
  ClipboardIcon,
  FolderIcon,
  SettingsIcon,
  AccountIcon,
  EditIcon,
  CloseIcon,
} from "../Icons";
import { GroupStatusIndicator } from "./GroupStatusIndicator";
import { SupportLink } from "./SupportLink";
import { AppWindow } from "lucide-react";
import { BookmarkIcon, LcdIcon } from "../Icons";

export interface MobileMenuSheetProps {
  isOpen: boolean;
  theme: Theme;
  textScale: TextScale;
  selectedGroupId: string;
  groupDoc: GroupDoc | null;
  selectedGroupRunning: boolean | null;
  onClose: () => void;
  onThemeChange: (theme: Theme) => void;
  onTextScaleChange: (scale: TextScale) => void;
  onOpenSearch: () => void;
  onOpenContext: () => void;
  /** Opens the workspace file tree as a full-screen surface; absent when unavailable. */
  onOpenFiles?: () => void;
  /**
   * The resource panel on a phone, whose header leaves room for the Group title: its open tabs, or
   * with none open, the way back to what was closed last.
   */
  resources?: { open: number; onOpen: () => void };
  /**
   * The Group's Presentation on a phone narrower than 440 px, whose header gives the
   * Presentation key's place to the realtime voice key.
   */
  presentation?: { attention: boolean; onOpen: () => void };
  onOpenSettings: () => void;
  canAccessAccount: boolean;
  /** This viewer may read the CCCC host: a confirmed administrator of the private Web. */
  hostStatusAllowed?: boolean;
  accountLabel?: string | null;
  onOpenAccount: () => void;
  onOpenGroupEdit?: () => void;
}

export function MobileMenuSheet({
  isOpen,
  theme,
  textScale,
  selectedGroupId,
  groupDoc,
  selectedGroupRunning,
  onClose,
  onThemeChange,
  onTextScaleChange,
  onOpenSearch,
  onOpenContext,
  onOpenFiles,
  resources,
  presentation,
  onOpenSettings,
  canAccessAccount,
  hostStatusAllowed = false,
  accountLabel,
  onOpenAccount,
  onOpenGroupEdit,
}: MobileMenuSheetProps) {
  const { modalRef } = useModalA11y(isOpen, onClose);
  const scrimRef = useScrimEntry<HTMLDivElement>(isOpen);
  const { t } = useTranslation(["layout", "chat"]);
  const selectedStatus = selectedGroupId
    ? getGroupStatusFromSource({
        running: selectedGroupRunning ?? undefined,
        state: groupDoc?.state,
        runtime_status: groupDoc?.runtime_status,
      })
    : null;
  const sectionCardClass = "border-t border-[var(--glass-border-subtle)] px-1 py-2";
  const sectionTitleClass =
    "px-2.5 pb-1 text-xs font-semibold uppercase tracking-[0.12em] text-[var(--color-text-muted)]";
  const rowButtonClass =
    "w-full flex min-h-11 items-center justify-between gap-3 rounded-lg px-3 py-2.5 text-sm transition-colors text-[var(--color-text-primary)] hover:bg-black/5 disabled:opacity-45 dark:hover:bg-white/6";

  if (!isOpen) return null;

  return (
    <div className="mobile-menu-viewport fixed inset-0 z-50">
      <div
        ref={scrimRef}
        className="absolute inset-0 glass-overlay"
        onPointerDown={(e) => {
          if (e.target === e.currentTarget) onClose();
        }}
        aria-hidden="true"
      />

      <div
        ref={modalRef}
        className="mobile-menu-panel rounded-t-3xl glass-modal"
        role="dialog"
        aria-modal="true"
        aria-label={t("menu")}
      >
        <div className="flex justify-center pt-3 pb-1 md:hidden" onClick={onClose}>
          <div className="w-12 h-1.5 rounded-full bg-black/15 dark:bg-white/20" data-sheet-handle />
        </div>

        <div className="px-6 pb-4 md:pt-5 flex items-center justify-between gap-3">
          <div className="min-w-0">
            <div
              className={classNames(
                "text-lg font-bold truncate",
                "text-[var(--color-text-primary)]",
              )}
            >
              {groupDoc?.title || (selectedGroupId ? selectedGroupId : t("menu"))}
            </div>
            {selectedStatus && (
              <div className="flex items-center gap-2 mt-1">
                <GroupStatusIndicator status={selectedStatus} variant="badge" />
              </div>
            )}
          </div>
          <button
            onClick={onClose}
            className={classNames(
              "h-11 w-11 rounded-lg transition-colors",
              "text-[var(--color-text-muted)] hover:text-[var(--color-text-primary)]",
            )}
            aria-label={t("closeMenu")}
          >
            <CloseIcon size={20} />
          </button>
        </div>

        <div className="mobile-menu-content p-4 space-y-4">
          {!selectedGroupId && (
            <div className={classNames("text-sm px-1 pb-2", "text-[var(--color-text-tertiary)]")}>
              {t("selectGroupToEnable")}
            </div>
          )}

          <button
            className={rowButtonClass}
            onClick={() => {
              onClose();
              onOpenSearch();
            }}
            disabled={!selectedGroupId}
          >
            <div className="flex items-center gap-3">
              <SearchIcon size={18} />
              <span>{t("searchMessagesButton")}</span>
            </div>
          </button>

          <section className={sectionCardClass}>
            <div className={sectionTitleClass}>{t("workspaceSection")}</div>
            {canAccessAccount ? (
              <button
                className={rowButtonClass}
                onClick={() => {
                  onClose();
                  onOpenAccount();
                }}
              >
                <div className="flex items-center gap-3">
                  <AccountIcon size={18} />
                  <span className="min-w-0 text-left">
                    <span className="block">{t("account")}</span>
                    {accountLabel ? (
                      <span
                        className="block max-w-56 truncate text-xs text-[var(--color-text-muted)]"
                        title={t("linkedAccount", { account: accountLabel })}
                      >
                        {accountLabel}
                      </span>
                    ) : null}
                  </span>
                </div>
              </button>
            ) : null}
            <button
              className={rowButtonClass}
              onClick={() => {
                onClose();
                onOpenContext();
              }}
              disabled={!selectedGroupId}
            >
              <div className="flex items-center gap-3">
                <ClipboardIcon size={18} />
                <span>{t("contextButton")}</span>
              </div>
            </button>
            {onOpenFiles ? (
              <button
                className={rowButtonClass}
                onClick={() => {
                  onClose();
                  onOpenFiles();
                }}
                disabled={!selectedGroupId}
              >
                <div className="flex items-center gap-3">
                  <FolderIcon size={18} />
                  <span>{t("workspaceFilesButton")}</span>
                </div>
              </button>
            ) : null}
            {presentation ? (
              <button
                className={`${rowButtonClass} min-[440px]:hidden`}
                onClick={() => {
                  onClose();
                  presentation.onOpen();
                }}
                data-mobile-menu-presentation
              >
                <div className="flex items-center gap-3">
                  <BookmarkIcon size={18} strokeWidth={1.25} aria-hidden="true" />
                  <span>{t("chat:presentationTitle")}</span>
                </div>
                {presentation.attention ? (
                  <span
                    data-status-dot="active"
                    className="h-2 w-2 rounded-full bg-cyan-500 dark:bg-cyan-200"
                    aria-hidden="true"
                  />
                ) : null}
              </button>
            ) : null}
            {resources ? (
              <button
                className={rowButtonClass}
                onClick={() => {
                  onClose();
                  resources.onOpen();
                }}
                data-mobile-menu-resources
              >
                <div className="flex items-center gap-3">
                  <LcdIcon icon={AppWindow} glyph="app-windows" className="h-[18px] w-[18px]" />
                  <span>
                    {t(resources.open ? "resourcesButton" : "reopenClosedResourcesButton")}
                  </span>
                </div>
                {resources.open ? (
                  <span className="tabular-nums text-[var(--color-text-tertiary)]">
                    {resources.open}
                  </span>
                ) : null}
              </button>
            ) : null}
            <button
              className={rowButtonClass}
              onClick={() => {
                onClose();
                onOpenSettings();
              }}
              disabled={!selectedGroupId && !canAccessAccount}
            >
              <div className="flex items-center gap-3">
                <SettingsIcon size={18} />
                <span>{t("settingsButton")}</span>
              </div>
            </button>
            {onOpenGroupEdit ? (
              <button
                className={rowButtonClass}
                onClick={() => {
                  onClose();
                  onOpenGroupEdit();
                }}
                disabled={!selectedGroupId}
              >
                <div className="flex items-center gap-3">
                  <EditIcon size={18} />
                  <span>{t("editGroupDetails")}</span>
                </div>
              </button>
            ) : null}
            <SupportLink className={rowButtonClass} onOpen={onClose}>
              {(icon, label) => (
                <div className="flex items-center gap-3">
                  {icon}
                  <span>{label}</span>
                </div>
              )}
            </SupportLink>
          </section>

          <section className={sectionCardClass}>
            <AppearancePreferences
              theme={theme}
              textScale={textScale}
              onThemeChange={onThemeChange}
              onTextScaleChange={onTextScaleChange}
              statusBarChoices={hostStatusAllowed}
            />
          </section>
        </div>
      </div>
    </div>
  );
}
