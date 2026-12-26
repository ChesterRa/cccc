import { toolbarIconKey } from "../ui/toolbarKey";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Code, Download, Eye, ExternalLink, Paperclip, RotateCcw, Save, X } from "lucide-react";
import { LcdIcon } from "../Icons";
import { LcdSpinner } from "../LcdSpinner";
import { classNames } from "../../utils/classNames";
import type { WorkspaceFile } from "../../types";
import { baseName } from "./workspaceTreeModel";
import { applyEditorText, editorText, formatBytes } from "./workspaceText";
import { workspaceContentUrl } from "../../services/api/workspace";
import { fetchWorkspaceFile } from "../../services/api";
import { frameAccessPaused } from "../../features/connect/frameAccess";
import { WorkspaceFilePreview } from "./WorkspaceFilePreview";
import { workspacePreviewKind } from "./workspacePreview";
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogTitle } from "../ui/dialog";

import type { WorkspaceFileNavigation, WorkspaceOpenFileOptions } from "./useWorkspaceEditor";

type Props = {
  groupId: string;
  file: WorkspaceFile;
  draft: string;
  setDraft: (content: string) => void;
  isDark: boolean;
  readOnly: boolean;
  saving: boolean;
  loading?: boolean;
  reloadVersion?: number;
  error: string;
  conflict: boolean;
  onClose: () => void;
  onSave: (content: string) => Promise<boolean>;
  onReload: () => void;
  onAttach: () => void;
  onOpenFile?: (path: string, options?: WorkspaceOpenFileOptions) => void;
  navigation?: WorkspaceFileNavigation | null;
  /** Inside the resource panel the tab carries the name, the unsaved mark and the close. */
  inPanel?: boolean;
  /** On screen; a hidden player is paused. */
  visible?: boolean;
};

export function WorkspaceFileViewer(props: Props) {
  const { groupId, file } = props;
  return (
    <FileViewer
      key={JSON.stringify([groupId, file.scope_key, file.scope_url, file.path])}
      {...props}
    />
  );
}

function FileViewer({
  groupId,
  file,
  draft,
  setDraft,
  isDark,
  readOnly,
  saving,
  loading = false,
  reloadVersion = 0,
  error,
  conflict,
  onClose,
  onSave,
  onReload,
  onAttach,
  onOpenFile,
  navigation,
  inPanel = false,
  visible = true,
}: Props) {
  const { t } = useTranslation("chat");
  const [showSource, setShowSource] = useState(false);
  const [confirmReload, setConfirmReload] = useState(false);
  const cancelReload = useRef<HTMLButtonElement>(null);
  const reloadButton = useRef<HTMLButtonElement>(null);
  const [nativeFragment, setNativeFragment] = useState(navigation?.fragment || "");
  useEffect(() => {
    if (navigation) {
      setShowSource(false);
      setNativeFragment(navigation.fragment);
    }
  }, [navigation]);
  const kind = workspacePreviewKind(file);
  const svgSource = file.mime_type === "image/svg+xml" && !file.binary && !file.truncated;
  const hasSourcePreview = svgSource || ["markdown", "csv", "tsv", "html"].includes(kind);
  const preview = kind !== "text" && !showSource;
  const dirty = draft !== file.content;
  const editable = !readOnly && !preview && !file.binary && !file.truncated;
  const [download, setDownload] = useState<"" | "checking" | "changed" | "failed" | "unsaved">("");
  const check = useRef(0);
  useLayoutEffect(() => {
    setDownload("");
    return () => {
      check.current += 1;
    };
  }, [file, dirty, loading, saving, visible]);
  const downloadText = async () => {
    if (dirty) return setDownload("unsaved");
    const request = ++check.current;
    setDownload("checking");
    try {
      const response = await fetchWorkspaceFile(groupId, file.path, file.scope_key, file.scope_url);
      if (request !== check.current) return;
      if (!response.ok || frameAccessPaused()) return setDownload("failed");
      const current = response.result;
      if (
        current.path !== file.path ||
        current.truncated ||
        current.binary ||
        !current.sha256 ||
        current.sha256 !== file.sha256 ||
        current.content !== file.content
      )
        return setDownload("changed");
      // A second request by path could download a later revision than the one just checked.
      const url = URL.createObjectURL(
        new Blob([current.content], { type: "application/octet-stream" }),
      );
      const link = document.createElement("a");
      link.download = baseName(file.path);
      link.href = url;
      document.body.appendChild(link);
      link.click();
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 30000);
      setDownload("");
    } catch {
      if (check.current === request) setDownload("failed");
    }
  };
  const downloadError =
    download === "failed"
      ? t("workspaceDownloadFailed")
      : download === "unsaved"
        ? t("workspaceDownloadUnsaved")
        : "";
  const changed = conflict || download === "changed";
  const contentUrl =
    workspaceContentUrl(groupId, file) +
    (reloadVersion ? `&reload=${reloadVersion}` : "") +
    (kind === "pdf" ? nativeFragment : "");
  const requestReload = () => {
    if (dirty) setConfirmReload(true);
    else onReload();
  };

  const fileActionClass = toolbarIconKey;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div
        className={classNames(
          "flex shrink-0 flex-wrap items-center gap-1 border-b px-2 py-1.5",
          "border-[var(--glass-border-subtle)]",
        )}
      >
        {inPanel ? (
          <span
            className="min-w-0 flex-1 basis-24 truncate text-xs text-[var(--color-text-tertiary)]"
            title={file.path}
          >
            {file.path}
          </span>
        ) : (
          <span className="min-w-0 flex-1 basis-24 truncate text-sm font-medium" title={file.path}>
            {baseName(file.path)}
            {dirty ? <span className="ml-1 opacity-60">•</span> : null}
            <span className="ml-2 truncate text-xs font-normal text-[var(--color-text-tertiary)]">
              {file.path}
            </span>
          </span>
        )}
        <span className="shrink-0 text-xs text-[var(--color-text-tertiary)]">
          {formatBytes(file.bytes)}
        </span>
        <button
          ref={reloadButton}
          type="button"
          onClick={requestReload}
          disabled={saving || loading}
          title={t("workspaceReload", { defaultValue: "Reload file" })}
          aria-label={t("workspaceReload", { defaultValue: "Reload file" })}
          className={fileActionClass}
        >
          {loading ? (
            <LcdSpinner className="h-3.5 w-3.5">
              <LcdIcon icon={RotateCcw} glyph="reload" className="h-3.5 w-3.5" />
            </LcdSpinner>
          ) : (
            <LcdIcon icon={RotateCcw} glyph="reload" className="h-3.5 w-3.5" />
          )}
        </button>
        {hasSourcePreview && (
          <button
            type="button"
            onClick={() => setShowSource(!showSource)}
            title={t(showSource ? "workspacePreview" : "workspaceViewSource")}
            aria-label={t(showSource ? "workspacePreview" : "workspaceViewSource")}
            className={fileActionClass}
          >
            {showSource ? (
              <LcdIcon icon={Eye} glyph="eye" className="h-3.5 w-3.5" />
            ) : (
              <LcdIcon icon={Code} glyph="code" className="h-3.5 w-3.5" />
            )}
          </button>
        )}
        {kind === "pdf" && (
          <a
            href={contentUrl}
            target="_blank"
            rel="noopener noreferrer"
            title={t("workspaceOpenSeparate")}
            aria-label={t("workspaceOpenSeparate")}
            className={fileActionClass}
          >
            <LcdIcon icon={ExternalLink} glyph="external-link" className="h-3.5 w-3.5" />
          </a>
        )}
        {!file.truncated && !file.binary ? (
          <button
            type="button"
            title={t("workspaceDownload")}
            aria-label={t("workspaceDownload")}
            className={fileActionClass}
            data-lcd-key
            disabled={loading || saving || download === "checking"}
            onClick={() => void downloadText()}
          >
            <LcdIcon icon={Download} glyph="download" className="h-3.5 w-3.5" />
          </button>
        ) : (
          <a
            href={workspaceContentUrl(groupId, file, true)}
            download={baseName(file.path)}
            title={t("workspaceDownload")}
            aria-label={t("workspaceDownload")}
            className={fileActionClass}
            data-lcd-key
          >
            <LcdIcon icon={Download} glyph="download" className="h-3.5 w-3.5" />
          </a>
        )}
        <button
          type="button"
          onClick={onAttach}
          title={t("workspaceAttachContext", { defaultValue: "Attach as context" })}
          className={classNames(fileActionClass, isDark ? "hover:bg-white/8" : "hover:bg-black/5")}
          data-lcd-key
        >
          <LcdIcon icon={Paperclip} glyph="attachment" className="h-3.5 w-3.5" />
        </button>
        {editable ? (
          <button
            type="button"
            disabled={!dirty || saving || loading}
            onClick={() => void onSave(draft)}
            title={t("workspaceSave", { defaultValue: "Save" })}
            data-lcd-key
            className={classNames(
              fileActionClass,
              !dirty || saving || loading
                ? "opacity-30"
                : isDark
                  ? "text-emerald-300 hover:bg-white/8"
                  : "text-emerald-600 hover:bg-black/5",
            )}
          >
            <LcdIcon icon={Save} glyph="save" className="h-3.5 w-3.5" />
          </button>
        ) : null}
        {inPanel ? null : (
          <button
            type="button"
            onClick={onClose}
            title={t("workspaceCloseFile", { defaultValue: "Close file" })}
            className={classNames(
              fileActionClass,
              isDark ? "hover:bg-white/8" : "hover:bg-black/5",
            )}
            data-lcd-key
          >
            <LcdIcon icon={X} glyph="close" className="h-3.5 w-3.5" />
          </button>
        )}
      </div>

      {error || downloadError || changed ? (
        <div
          className={classNames(
            "flex items-center gap-2 px-3 py-2 text-xs",
            isDark ? "bg-rose-400/10 text-rose-200" : "bg-rose-500/8 text-rose-700",
          )}
          data-status-tone="error"
        >
          <span className="min-w-0 flex-1">
            {changed
              ? t("workspaceConflict", {
                  defaultValue:
                    "This file changed on disk since you opened it. Reload to see the latest version.",
                })
              : error || downloadError}
          </span>
          {changed ? (
            <button
              type="button"
              onClick={requestReload}
              disabled={saving || loading}
              className="flex shrink-0 items-center gap-1 rounded-md px-1.5 py-0.5 underline-offset-2 hover:underline"
            >
              <LcdIcon icon={RotateCcw} glyph="reload" className="h-3 w-3" />
              {t("workspaceReload", { defaultValue: "Reload file" })}
            </button>
          ) : null}
        </div>
      ) : null}

      {editable ? (
        <textarea
          data-workspace-editor="true"
          data-workspace-scroll
          value={editorText(draft)}
          spellCheck={false}
          onChange={(event) => setDraft(applyEditorText(draft, event.target.value, file.content))}
          onKeyDown={(event) => {
            if ((event.metaKey || event.ctrlKey) && event.key === "s") {
              event.preventDefault();
              if (dirty && !saving && !loading) void onSave(draft);
            }
          }}
          className={classNames(
            "min-h-0 flex-1 resize-none bg-transparent px-3 py-2 font-mono text-xs leading-relaxed outline-none",
            isDark ? "text-slate-200" : "text-slate-800",
          )}
          data-workspace-text
        />
      ) : (
        <WorkspaceFilePreview
          groupId={groupId}
          file={file}
          content={draft}
          contentUrl={contentUrl}
          isDark={isDark}
          showSource={showSource}
          onOpenFile={onOpenFile}
          navigation={navigation}
          visible={visible}
        />
      )}
      <Dialog open={confirmReload} onOpenChange={setConfirmReload}>
        <DialogContent
          className="gap-4 p-6"
          onEscapeKeyDown={(event) => event.stopPropagation()}
          onKeyDown={(event) => {
            // Keep the enclosing phone surface's document handlers out of this dialog.
            if (event.key === "Tab") event.stopPropagation();
          }}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            cancelReload.current?.focus();
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            reloadButton.current?.focus();
          }}
        >
          <DialogTitle className="pr-8">
            {t("workspaceReloadConfirm", { defaultValue: "Discard edits and reload?" })}
          </DialogTitle>
          <DialogDescription>
            {t("workspaceReloadWarning", {
              defaultValue:
                "Unsaved changes in this file will be replaced with its latest contents from disk.",
            })}
          </DialogDescription>
          <div className="flex flex-wrap justify-end gap-2">
            <DialogClose asChild>
              <button
                ref={cancelReload}
                type="button"
                className="rounded-lg border border-[var(--glass-border-subtle)] px-3 py-2 text-sm"
              >
                {t("workspaceCancel", { defaultValue: "Cancel" })}
              </button>
            </DialogClose>
            <button
              type="button"
              disabled={saving || loading}
              className="rounded-lg bg-[var(--color-accent-primary)] px-3 py-2 text-sm text-[var(--primary-foreground)] disabled:opacity-40"
              onClick={() => {
                setConfirmReload(false);
                onReload();
              }}
            >
              {t("workspaceDiscardReload", { defaultValue: "Discard and reload" })}
            </button>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}
