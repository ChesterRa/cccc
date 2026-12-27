import { useEffect, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { reloadPageOnRequest } from "../../features/connect/reloadPage";
import { useAvailableRelease } from "../../hooks/useReleaseNotice";
import type { ReleaseNotice } from "../../services/api/update";
import { useNoticeFocusRestore } from "./useNoticeFocusRestore";

export const noticeFocusClass =
  "focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]";
export const noticeActionClass = `min-h-9 rounded-md border border-[var(--color-border-primary)] px-3 ${noticeFocusClass}`;

/** One line across the top of the page, with what can be done about it. */
export function TopNotice({ message, children }: { message: string; children?: ReactNode }) {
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

export function WebUpdateNotice({ onDismiss }: { onDismiss: () => void }) {
  const { t } = useTranslation("layout");

  return (
    <TopNotice message={t("webUpdateAvailable")}>
      <button
        type="button"
        data-lcd-key
        className={noticeActionClass}
        onClick={() => reloadPageOnRequest(t("webUpdateReloadConfirm"))}
      >
        {t("webUpdateReload")}
      </button>
      <button type="button" data-lcd-key className={noticeActionClass} onClick={onDismiss}>
        {t("webUpdateLater")}
      </button>
    </TopNotice>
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
  // The sidebar's own row waits while this one, on the same screen, says the same.
  useEffect(() => {
    useAvailableRelease.setState({ noticeShown: true });
    return () => useAvailableRelease.setState({ noticeShown: false });
  }, []);
  return (
    <TopNotice message={t("releaseUpdateAvailable", { version: notice.version })}>
      <a
        href={notice.release_notes_url}
        target="_blank"
        rel="noreferrer"
        className={`inline-flex min-h-9 items-center px-2 underline ${noticeFocusClass}`}
      >
        {t("settings:update.releaseNotes")}
      </a>
      <button type="button" data-lcd-key className={noticeActionClass} onClick={onOpenUpdate}>
        {t("releaseMarkerAction")}
      </button>
      <button type="button" data-lcd-key className={noticeActionClass} onClick={onDismiss}>
        {t("common:dismiss")}
      </button>
    </TopNotice>
  );
}
