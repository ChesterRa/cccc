import { useTranslation } from "react-i18next";
import { NewsDot, PendingIndicatorText } from "../../features/pendingReplies/PendingIndicator";
import {
  pendingIndicatorSummaryLabel,
  type PendingIndicator,
} from "../../features/pendingReplies/indicator";
import { useAnyGroupNews } from "../../features/pendingReplies/useVisiblePendingSummary";
import { useAvailableRelease } from "../../hooks/useReleaseNotice";
import { MenuIcon } from "../Icons";
import { IconButton } from "../ui/icon-button";

export function MobileSidebarKey({
  onOpenSidebar,
  chetAttention,
  pending,
}: {
  onOpenSidebar: () => void;
  chetAttention?: boolean;
  pending?: PendingIndicator | null;
}) {
  const { t } = useTranslation("layout");
  const release = useAvailableRelease((state) => state.version);
  const news = useAnyGroupNews() && !pending;
  const label = [
    t("openSidebar"),
    release && t("releaseMarker", { version: release }),
    pending && pendingIndicatorSummaryLabel(t, pending),
    news && t("newMessageForYou"),
    chetAttention && `Chet · ${t("codexVoiceAttention")}`,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <IconButton
      type="button"
      variant="ghost"
      className="relative -ml-1 h-11 w-11 shrink-0 text-[var(--color-text-secondary)] md:hidden"
      onClick={(event) => {
        // Remember the drawer's opener even on touch browsers that do not focus tapped buttons.
        event.currentTarget.focus({ preventScroll: true });
        onOpenSidebar();
      }}
      data-sidebar-toggle="true"
      label={label}
    >
      <MenuIcon size={18} />
      {pending && (
        <span className="absolute -right-1 -top-1">
          <PendingIndicatorText indicator={pending} />
        </span>
      )}
      {news && <NewsDot className="pointer-events-none absolute right-2 top-2" />}
      {release && (
        <span
          className="pointer-events-none absolute bottom-1.5 left-1.5 h-2 w-2 bg-[var(--color-text-primary)]"
          data-release-dot
          aria-hidden="true"
        />
      )}
      {chetAttention && (
        <span
          className="pointer-events-none absolute left-1 top-1 h-1.5 w-1.5 rounded-full bg-amber-600 dark:bg-amber-300"
          data-chet-attention
          aria-hidden="true"
        />
      )}
    </IconButton>
  );
}
