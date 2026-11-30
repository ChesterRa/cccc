import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { ReleaseNotice } from "../../services/api/update";
import { useNoticeFocusRestore } from "./useNoticeFocusRestore";

const actionFocusClass =
  "focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]";
const actionClass = `min-h-9 rounded-md border border-[var(--color-border-primary)] px-3 ${actionFocusClass}`;

function UpdateNotice({ message, children }: { message: string; children: ReactNode }) {
  const { rootRef, onFocusCapture } = useNoticeFocusRestore();

  return (
    <aside
      ref={rootRef}
      onFocusCapture={onFocusCapture}
      className="border-b border-[var(--color-border-primary)] bg-[var(--color-bg-elevated)] px-3 py-2 text-sm text-[var(--color-text-primary)]"
    >
      <div className="mx-auto flex max-w-5xl flex-wrap items-center gap-x-3 gap-y-2">
        <p role="status" className="min-w-0 flex-1 basis-48">
          {message}
        </p>
        <div className="flex flex-wrap items-center gap-2">{children}</div>
      </div>
    </aside>
  );
}

export function WebUpdateNotice({
  onDismiss,
  onReload,
}: {
  onDismiss: () => void;
  onReload: () => void;
}) {
  const { t } = useTranslation("layout");

  return (
    <UpdateNotice message={t("webUpdateAvailable")}>
      <button
        type="button"
        data-lcd-key
        className={actionClass}
        onClick={() => {
          if (window.confirm(t("webUpdateReloadConfirm"))) onReload();
        }}
      >
        {t("webUpdateReload")}
      </button>
      <button type="button" data-lcd-key className={actionClass} onClick={onDismiss}>
        {t("webUpdateLater")}
      </button>
    </UpdateNotice>
  );
}

export function ReleaseUpdateNotice({
  notice,
  onOpenUpdate,
  onDismiss,
}: {
  notice: ReleaseNotice;
  onOpenUpdate: () => void;
  onDismiss: () => void;
}) {
  const { t } = useTranslation(["layout", "settings", "common"]);
  return (
    <UpdateNotice message={t("releaseUpdateAvailable", { version: notice.version })}>
      <a
        href={notice.release_notes_url}
        target="_blank"
        rel="noreferrer"
        className={`inline-flex min-h-9 items-center px-2 underline ${actionFocusClass}`}
      >
        {t("settings:update.releaseNotes")}
      </a>
      <button type="button" data-lcd-key className={actionClass} onClick={onOpenUpdate}>
        {t("releaseUpdateView")}
      </button>
      <button type="button" data-lcd-key className={actionClass} onClick={onDismiss}>
        {t("common:dismiss")}
      </button>
    </UpdateNotice>
  );
}
