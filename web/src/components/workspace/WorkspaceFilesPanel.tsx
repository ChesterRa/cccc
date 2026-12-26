import { SidePanelButton, SidePanelHeader } from "../layout/SidePanelHeader";
import { PhoneFilePendingIndicator } from "../../features/pendingReplies/PendingIndicator";
import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowRight, MoreHorizontal, RefreshCw } from "lucide-react";
import { LcdIcon } from "../Icons";
import { classNames } from "../../utils/classNames";
import { useCopyFeedback } from "../../hooks/useCopyFeedback";
import { workspaceContentUrl } from "../../services/api/workspace";
import { WorkspaceChangesPanel } from "./WorkspaceChangesPanel";
import { useWorkspaceActions } from "./useWorkspaceActions";
import { workspaceAbsolutePath, workspaceRelativePath } from "./workspacePath";
import type { WorkspaceEntry } from "../../types";
import { WorkspaceEntryMenu, type WorkspaceMenuItem } from "./WorkspaceEntryMenu";
import { WorkspaceTree } from "./WorkspaceTree";
import { UnderlineTabs } from "../ui/underline-tabs";
import { WorkspaceFilesPlaceholder } from "./WorkspaceFilesPlaceholder";
import type { WorkspaceFilesController } from "./useWorkspaceFiles";

type Props = {
  /**
   * Owned by the chat shell, because the opened file renders in the main area while this
   * panel keeps showing the tree.
   */
  files: WorkspaceFilesController;
  isDark: boolean;
  /** Blocks file changes; the phone sheet sets it even on a writable page. */
  readOnly: boolean;
  /** Shows the attach command when the Group has no workspace; off where the chat page already shows it. */
  showAttachCommand: boolean;
  onClose: () => void;
  /** Drops a workspace-relative path into the composer so an Actor can act on it. */
  onAttachPath: (path: string) => void;
  /** Pins a workspace file to a Presentation slot, when the group allows it. */
  onPinPath?: (path: string) => void;
};

type MenuState = { entry?: WorkspaceEntry; x: number; y: number; anchor: HTMLElement } | null;

export function WorkspaceFilesPanel(props: Props) {
  const { groupId, scopeKey, scopeUrl } = props.files;
  return <FilesPanel key={JSON.stringify([groupId, scopeKey, scopeUrl])} {...props} />;
}

function FilesPanel({
  files,
  isDark,
  readOnly,
  showAttachCommand,
  onClose,
  onAttachPath,
  onPinPath,
}: Props) {
  const { t } = useTranslation("chat");
  const copyWithFeedback = useCopyFeedback();
  const actions = useWorkspaceActions(files, readOnly || files.mode !== "files");
  const [menu, setMenu] = useState<MenuState>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const { completeReveal } = files;
  const revealRow = useCallback(
    (row: HTMLElement) => {
      // The user may have moved to the editor, composer or an overlay during the lookup.
      if (panelRef.current?.contains(document.activeElement)) {
        row.scrollIntoView({ block: "nearest" });
        row.focus({ preventScroll: true });
      }
      completeReveal();
    },
    [completeReveal],
  );

  const [pathInput, setPathInput] = useState("");
  const [pathError, setPathError] = useState("");

  const openContextMenu = useCallback(
    (entry: WorkspaceEntry, x: number, y: number, anchor: HTMLElement) => {
      setMenu({ entry, x, y, anchor });
    },
    [],
  );

  const openFile = useCallback(
    (path: string) => {
      void files.openFile(path);
    },
    [files],
  );

  // The menu closes on select, so the result shows in the global notice.
  const copy = useCallback(
    (value: string) => {
      void copyWithFeedback(value, {
        successMessage: t("common:copied"),
        errorMessage: t("common:copyFailed"),
      });
    },
    [copyWithFeedback, t],
  );

  const menuItems = (entry: WorkspaceEntry): WorkspaceMenuItem[] => {
    const absolute = workspaceAbsolutePath(files.rootPath, entry.path);
    const items: WorkspaceMenuItem[] = [
      {
        key: "attach",
        label: t("workspaceAttachContext", { defaultValue: "Attach as context" }),
        disabled: !!entry.unavailable,
        onSelect: () => onAttachPath(entry.path),
      },
      {
        key: "copy-relative",
        label: t("workspaceCopyRelativePath", { defaultValue: "Copy relative path" }),
        onSelect: () => copy(entry.path),
      },
      {
        key: "copy-absolute",
        label: t("workspaceCopyPath", { defaultValue: "Copy absolute path" }),
        onSelect: () => copy(absolute),
      },
    ];
    if (!entry.is_dir) {
      items.push({
        key: "download",
        label: t("workspaceDownload", { defaultValue: "Download" }),
        disabled: !!entry.unavailable,
        href: workspaceContentUrl(
          files.groupId,
          { path: entry.path, scope_key: files.scopeKey, scope_url: files.scopeUrl },
          true,
        ),
        download: entry.name,
      });
    }
    if (!entry.is_dir && onPinPath && !readOnly) {
      items.push({
        key: "pin",
        label: t("workspacePinToSlot", { defaultValue: "Pin to a Presentation slot" }),
        disabled: !!entry.unavailable,
        onSelect: () => onPinPath(entry.path),
      });
    }
    return [...items, ...actions.entryItems(entry)];
  };

  const attachCommand = `cccc attach . --group ${files.groupId}`;
  const rootDirectory = files.tree.directories[""];
  const rootError = files.scopeAvailable
    ? rootDirectory?.error || ""
    : t("workspaceNoScope", { defaultValue: "Attach a workspace to this Group to browse files." });
  const scopePath = files.rootPath || files.scopeUrl;
  const scopeName = scopePath?.split(/[\\/]/).filter(Boolean).at(-1) || scopePath;
  // The path stays on one line: when it is too long the start gives way and the
  // workspace's own folder name stays readable. Hover shows the whole path.
  const scopeParent =
    scopePath && scopeName && scopeName !== scopePath
      ? scopePath.slice(0, scopePath.lastIndexOf(scopeName))
      : "";
  const filesLabel = t("workspaceFilesTitle", { defaultValue: "Files" });
  const changesLabel = t("workspaceGit.changes");

  return (
    <div
      {...actions.dragProps}
      ref={panelRef}
      className="flex h-full min-h-0 min-w-0 flex-col"
      onPointerDownCapture={completeReveal}
      onKeyDownCapture={completeReveal}
    >
      <SidePanelHeader
        title={files.mode === "changes" ? changesLabel : filesLabel}
        headingContent={
          <>
            <UnderlineTabs
              ariaLabel={t("workspaceGit.view")}
              idBase="workspace-mode"
              showDivider={false}
              tabs={[
                { id: "files", label: filesLabel, panelId: "workspace-mode-panel" },
                { id: "changes", label: changesLabel, panelId: "workspace-mode-panel" },
              ]}
              activeId={files.mode}
              onChange={(mode) => {
                setMenu(null);
                files.setMode(mode as WorkspaceFilesController["mode"]);
              }}
            />
            {scopePath && (
              <p
                className="flex min-w-0 px-1 font-mono text-xs leading-5 text-[var(--color-text-secondary)]"
                title={scopePath}
                data-workspace-path
              >
                {scopeParent ? <span className="min-w-0 truncate">{scopeParent}</span> : null}
                <span className="min-w-0 max-w-full shrink-0 truncate">{scopeName}</span>
              </p>
            )}
          </>
        }
        onClose={onClose}
        closeLabel={t("workspaceClose", { defaultValue: "Close files" })}
        closeBadge={<PhoneFilePendingIndicator />}
      >
        {files.mode === "files" && (
          <SidePanelButton
            title={t("workspaceOptions", { defaultValue: "File browser options" })}
            aria-haspopup="menu"
            aria-expanded={!!menu && !menu.entry}
            onClick={(event) => {
              const anchor = event.currentTarget;
              const rect = anchor.getBoundingClientRect();
              setMenu({ anchor, x: rect.left, y: rect.bottom });
            }}
          >
            <LcdIcon icon={MoreHorizontal} glyph="more-horizontal" />
          </SidePanelButton>
        )}
        <SidePanelButton
          title={t("workspaceRefresh", { defaultValue: "Refresh directory" })}
          onClick={files.refresh}
          disabled={!files.scopeAvailable}
        >
          <LcdIcon icon={RefreshCw} glyph="reload" />
        </SidePanelButton>
      </SidePanelHeader>

      <div
        role="tabpanel"
        id="workspace-mode-panel"
        aria-labelledby={`workspace-mode-tab-${files.mode}`}
        className="flex min-h-0 flex-1 flex-col"
      >
        {files.mode === "changes" ? (
          <WorkspaceChangesPanel files={files} />
        ) : (
          <>
            {actions.controls}
            {files.scopeAvailable ? (
              <form
                className="flex shrink-0 gap-1 border-b border-[var(--glass-border-subtle)] p-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  const path = workspaceRelativePath(pathInput, files.rootPath);
                  if (path === null) {
                    setPathError(
                      t("workspacePathInvalid", {
                        defaultValue: "Enter a file or folder path inside this workspace.",
                      }),
                    );
                    return;
                  }
                  setPathError("");
                  void files.locatePath(path);
                }}
              >
                <input
                  type="text"
                  value={pathInput}
                  onChange={(event) => {
                    setPathInput(event.target.value);
                    setPathError("");
                  }}
                  aria-label={t("workspaceOpenPath", { defaultValue: "Go to file or folder" })}
                  placeholder={t("workspaceOpenPath", { defaultValue: "Go to file or folder" })}
                  className="min-w-0 flex-1 rounded-md border border-[var(--glass-border-subtle)] bg-transparent px-2 py-1 text-xs outline-none focus:border-[var(--color-border-focus)]"
                />
                <SidePanelButton
                  type="submit"
                  title={t("workspaceOpenFile", { defaultValue: "Go" })}
                  disabled={!pathInput.trim()}
                  aria-busy={files.pathLoading || files.fileLoading}
                >
                  <LcdIcon icon={ArrowRight} glyph="arrow-right" />
                </SidePanelButton>
              </form>
            ) : null}
            {files.scopeAvailable && (pathError || files.pathError) ? (
              <p role="alert" className="px-3 py-2 text-xs text-rose-600" data-status-tone="error">
                {pathError ||
                  (files.missingPath
                    ? t("workspacePathNotFound", { path: files.missingPath })
                    : files.pathError)}
              </p>
            ) : null}

            {/* With no open viewer, read errors belong next to the tree. */}
            {!files.file && files.fileError ? (
              <div
                className={classNames(
                  "px-3 py-2 text-[12px]",
                  isDark ? "bg-rose-400/10 text-rose-200" : "bg-rose-500/8 text-rose-700",
                )}
                data-status-tone="error"
              >
                {files.fileError}
              </div>
            ) : null}

            {!files.scopeAvailable && showAttachCommand ? (
              // The way to attach, so a phone reader need not close the panel to find it.
              <div className="flex flex-col items-center gap-2 px-3 py-6 text-center text-[12px]">
                <div className="opacity-60">{rootError}</div>
                <div className="flex max-w-full items-center gap-2">
                  <code className="min-w-0 truncate text-[11px]" title={attachCommand}>
                    {attachCommand}
                  </code>
                  <button
                    type="button"
                    className="min-h-[36px] shrink-0 rounded-lg border border-[var(--glass-border-subtle)] px-2 py-1 text-[11px] font-medium pointer-fine:min-h-8 pointer-fine:text-[13px]"
                    data-lcd-key
                    onClick={() => {
                      void copyWithFeedback(attachCommand, {
                        successMessage: t("common:copied"),
                        errorMessage: t("common:copyFailed"),
                      });
                    }}
                  >
                    {t("common:copy")}
                  </button>
                </div>
              </div>
            ) : rootError ? (
              <div className="px-3 py-6 text-center text-[12px] opacity-60">{rootError}</div>
            ) : files.rows.length === 0 ? (
              <WorkspaceFilesPlaceholder
                loading={!rootDirectory || rootDirectory.loading}
                showIgnored={files.showIgnored}
                onShowIgnored={() => files.setShowIgnored(true)}
              />
            ) : (
              <WorkspaceTree
                onDragEntry={actions.startDrag}
                dropTarget={actions.dropTarget}
                rows={files.rows}
                selectedPath={files.selectedPath}
                onToggleDirectory={files.toggleDirectory}
                onOpenFile={openFile}
                onRetryDirectory={files.retryDirectory}
                onContextMenu={openContextMenu}
                revealRequest={files.revealRequest}
                onReveal={revealRow}
              />
            )}
          </>
        )}
      </div>
      {menu ? (
        <WorkspaceEntryMenu
          x={menu.x}
          y={menu.y}
          anchor={menu.anchor}
          label={
            menu.entry
              ? menu.entry.name
              : t("workspaceOptions", { defaultValue: "File browser options" })
          }
          items={
            menu.entry
              ? menuItems(menu.entry)
              : [
                  ...actions.createItems(""),
                  {
                    key: "ignored",
                    label: t("workspaceHideIgnored", { defaultValue: "Hide Git-ignored files" }),
                    checked: !files.showIgnored,
                    onSelect: () => files.setShowIgnored(!files.showIgnored),
                  },
                  {
                    key: "reveal",
                    label: t("workspaceRevealFile", { defaultValue: "Reveal current file" }),
                    disabled: !files.file,
                    onSelect: () => {
                      if (files.file) files.revealFile(files.file.path);
                    },
                  },
                  {
                    key: "collapse",
                    label: t("workspaceCollapseAll", { defaultValue: "Collapse all folders" }),
                    disabled: !files.tree.expanded.length,
                    onSelect: files.collapseAll,
                  },
                ]
          }
          isDark={isDark}
          onClose={() => setMenu(null)}
        />
      ) : null}
    </div>
  );
}
