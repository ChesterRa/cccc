import { useTranslation } from "react-i18next";
import { useAvailableRelease } from "../../hooks/useReleaseNotice";
import { useModalStore } from "../../stores";
import { classNames } from "../../utils/classNames";
import { DownloadIcon } from "../Icons";

/**
 * The sidebar's row for a newer release. It stays until the instance is updated, also after the
 * notice at the top was closed, and opens the same check and choice as that notice. Beside that
 * notice it would say everything twice; on a phone the open drawer covers the notice.
 */
export function ReleaseMarker({ collapsed, onOpen }: { collapsed: boolean; onOpen?: () => void }) {
  const { t } = useTranslation("layout");
  const version = useAvailableRelease((state) => state.version);
  const noticeShown = useAvailableRelease((state) => state.noticeShown);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  if (!version) return null;
  const label = t("releaseMarker", { version });
  return (
    <button
      type="button"
      data-release-marker
      title={label}
      aria-label={label}
      onClick={() => {
        onOpen?.();
        openSettingsTarget({ scope: "global", tab: "update", checkRelease: true });
      }}
      className={classNames(
        "flex shrink-0 items-center gap-2 bg-[var(--color-text-primary)] text-[13px] font-medium text-[var(--color-bg-primary)] focus-visible:outline-2 focus-visible:-outline-offset-4 focus-visible:outline-[var(--color-bg-primary)]",
        collapsed ? "h-10 justify-center" : "min-h-11 px-4 md:min-h-10",
        noticeShown && "md:hidden",
      )}
    >
      <DownloadIcon size={16} />
      {collapsed ? null : (
        <>
          <span className="min-w-0 flex-1 truncate text-left">{label}</span>
          <span className="underline underline-offset-2">{t("releaseMarkerAction")}</span>
        </>
      )}
    </button>
  );
}
