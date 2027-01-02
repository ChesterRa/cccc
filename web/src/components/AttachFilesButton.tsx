import { useRef } from "react";
import { useTranslation } from "react-i18next";
import { AttachmentIcon } from "./Icons";
import { IconButton } from "./ui/icon-button";

/**
 * The composer's Attach file control, where else the user writes to a member: a question's
 * answer box and a step waiting in the inbox. A phone can seldom paste a file, so this opens the
 * system picker. The chosen files go to onFiles, which applies the composer's limits.
 */
export function AttachFilesButton({
  onFiles,
  disabled,
}: {
  onFiles: (files: File[]) => void;
  disabled?: boolean;
}) {
  const { t } = useTranslation("chat");
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <input
        ref={input}
        type="file"
        multiple
        className="hidden"
        tabIndex={-1}
        aria-hidden="true"
        data-attach-files-input
        onChange={(event) => {
          const files = Array.from(event.target.files || []);
          // The same file can be chosen again after it was removed from the tray.
          event.target.value = "";
          if (files.length > 0) onFiles(files);
        }}
      />
      <IconButton
        type="button"
        variant="ghost"
        size="touch"
        className="pointer-fine:h-9 pointer-fine:w-9"
        label={t("attachFile")}
        disabled={disabled}
        data-attach-files
        onClick={() => input.current?.click()}
      >
        <AttachmentIcon size={18} />
      </IconButton>
    </>
  );
}
