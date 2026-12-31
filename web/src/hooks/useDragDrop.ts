// Drag-and-drop file handling.
import { useEffect, useRef, useState, useCallback } from "react";
import i18n from "i18next";
import { useUIStore, useComposerStore } from "../stores";
import { useShallow } from "zustand/react/shallow";
import { transferFiles } from "../utils/clipboardFiles";

const WEB_MAX_FILE_MB = 100;
const WEB_MAX_FILE_BYTES = WEB_MAX_FILE_MB * 1024 * 1024;

export function formatAttachmentsTooLargeError(tooLarge: File[]): string {
  const fallbackName =
    i18n.isInitialized && i18n.exists("chat:attachmentDefaultName")
      ? i18n.t("chat:attachmentDefaultName")
      : "file";
  const names = tooLarge
    .slice(0, 3)
    .map((f) => f.name || fallbackName)
    .join(", ");
  if (tooLarge.length > 3) {
    const more = tooLarge.length - 3;
    if (i18n.isInitialized && i18n.exists("chat:attachmentsExceedLimitMore")) {
      return i18n.t("chat:attachmentsExceedLimitMore", { maxMb: WEB_MAX_FILE_MB, names, more });
    }
    return `Attachments exceed ${WEB_MAX_FILE_MB} MiB: ${names} (+${more} more)`;
  }
  if (i18n.isInitialized && i18n.exists("chat:attachmentsExceedLimit")) {
    return i18n.t("chat:attachmentsExceedLimit", { maxMb: WEB_MAX_FILE_MB, names });
  }
  return `Attachments exceed ${WEB_MAX_FILE_MB} MiB: ${names}`;
}

export function formatFolderAttachmentsError(names: string[]): string {
  const more = names.length > 3 ? ` (+${names.length - 3})` : "";
  const shown = names.slice(0, 3).join(", ") + more;
  if (i18n.isInitialized && i18n.exists("chat:attachmentsFolderNotSupported")) {
    return i18n.t("chat:attachmentsFolderNotSupported", { names: shown });
  }
  return `Folders can't be attached: ${shown}. Open the folder and choose the files inside.`;
}

export function partitionAttachments(
  files: File[],
  existingBytes = 0,
): { accepted: File[]; rejected: File[] } {
  let acceptedBytes = Math.max(0, existingBytes);
  const accepted: File[] = [];
  const rejected: File[] = [];
  for (const file of files) {
    if (file.size > WEB_MAX_FILE_BYTES || acceptedBytes + file.size > WEB_MAX_FILE_BYTES) {
      rejected.push(file);
      continue;
    }
    acceptedBytes += file.size;
    accepted.push(file);
  }
  return { accepted, rejected };
}

interface UseDragDropOptions {
  selectedGroupId: string;
}

export function useDragDrop({ selectedGroupId }: UseDragDropOptions) {
  const { showError } = useUIStore(useShallow((s) => ({ showError: s.showError })));
  const { appendComposerFiles, composerFiles } = useComposerStore(
    useShallow((s) => ({
      appendComposerFiles: s.appendComposerFiles,
      composerFiles: s.composerFiles,
    })),
  );

  const [dropOverlayOpen, setDropOverlayOpen] = useState(false);
  const dragDepthRef = useRef<number>(0);

  // Handle adding files to the composer.
  const handleAppendComposerFiles = useCallback(
    (incoming: File[], folders: readonly string[] = []) => {
      // Folders were set aside where the browser handed them over; say so even when no file
      // came. One notice carries everything that was refused: a second would replace the first.
      const refused = folders.length > 0 ? [formatFolderAttachmentsError([...folders])] : [];
      const files = Array.from(incoming || []);
      if (files.length === 0) {
        if (refused.length > 0) showError(refused.join(" "));
        return;
      }

      const existingBytes = composerFiles.reduce(
        (total, file) => total + Math.max(0, file.size),
        0,
      );
      const { accepted: ok, rejected: tooLarge } = partitionAttachments(files, existingBytes);

      if (tooLarge.length > 0) refused.push(formatAttachmentsTooLargeError(tooLarge));
      if (refused.length > 0) showError(refused.join(" "));

      // Both work views show the composer, which stays expanded while it holds
      // files, so adding them keeps the view the user is in.
      if (ok.length > 0) appendComposerFiles(ok);
    },
    [showError, appendComposerFiles, composerFiles],
  );

  // Drag/drop event listeners.
  useEffect(() => {
    const inWorkspace = (e: DragEvent) => {
      if (!(e.target instanceof Element) || !e.target.closest("[data-workspace-drop]"))
        return false;
      dragDepthRef.current = 0;
      setDropOverlayOpen(false);
      return true;
    };
    const hasFiles = (e: DragEvent) => {
      const dt = e.dataTransfer;
      if (!dt) return false;
      try {
        if (dt.types && Array.from(dt.types).includes("Files")) return true;
        if (dt.items && Array.from(dt.items).some((it) => it.kind === "file")) return true;
      } catch {
        // ignore
      }
      return dt.files && dt.files.length > 0;
    };

    const onDragEnter = (e: DragEvent) => {
      if (inWorkspace(e) || !hasFiles(e)) return;
      e.preventDefault();
      // With no Group shown to take the files, a drop only asks for one: nothing invites it.
      if (!selectedGroupId) return;
      dragDepthRef.current += 1;
      setDropOverlayOpen(true);
    };

    const onDragOver = (e: DragEvent) => {
      if (inWorkspace(e) || !hasFiles(e)) return;
      e.preventDefault();
    };

    const onDragLeave = (e: DragEvent) => {
      if (inWorkspace(e) || !hasFiles(e)) return;
      dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
      if (dragDepthRef.current === 0) setDropOverlayOpen(false);
    };

    const onDrop = (e: DragEvent) => {
      if (inWorkspace(e) || !hasFiles(e)) return;
      e.preventDefault();
      dragDepthRef.current = 0;
      setDropOverlayOpen(false);

      const { files, folders } = transferFiles(e.dataTransfer, "drop");
      if (files.length === 0 && folders.length === 0) return;
      if (!selectedGroupId) {
        showError(
          i18n.isInitialized && i18n.exists("chat:selectGroupFirst")
            ? i18n.t("chat:selectGroupFirst")
            : "Select a group first.",
        );
        return;
      }
      handleAppendComposerFiles(files, folders);
    };

    window.addEventListener("dragenter", onDragEnter, true);
    window.addEventListener("dragover", onDragOver, true);
    window.addEventListener("dragleave", onDragLeave, true);
    window.addEventListener("drop", onDrop, true);

    return () => {
      window.removeEventListener("dragenter", onDragEnter, true);
      window.removeEventListener("dragover", onDragOver, true);
      window.removeEventListener("dragleave", onDragLeave, true);
      window.removeEventListener("drop", onDrop, true);
    };
  }, [handleAppendComposerFiles, selectedGroupId, showError]);

  // Reset drag/drop state.
  const resetDragDrop = useCallback(() => {
    dragDepthRef.current = 0;
    setDropOverlayOpen(false);
  }, []);

  return { dropOverlayOpen, handleAppendComposerFiles, resetDragDrop, WEB_MAX_FILE_MB };
}
