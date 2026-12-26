import {
  useGroupNews,
  usePendingTotal,
  useVisiblePendingSummary,
} from "./useVisiblePendingSummary";
import { useUIStore } from "../../stores/useUIStore";
import { useTranslation } from "react-i18next";
import { classNames } from "../../utils/classNames";
import {
  pendingIndicator,
  pendingIndicatorStatusLabel,
  pendingIndicatorTone,
  type PendingIndicator as Indicator,
} from "./indicator";

export function PendingIndicatorText({ indicator }: { indicator: Indicator }) {
  const { t } = useTranslation("layout");
  const tone = pendingIndicatorTone(indicator);
  const label = pendingIndicatorStatusLabel(t, indicator);
  const badgeClass =
    tone === "attention"
      ? "inline-flex min-w-[20px] justify-center rounded-full bg-[var(--color-accent-primary)] px-1.5 py-0.5 text-[10px] font-semibold leading-4 text-[var(--color-bg-primary)]"
      : "inline-flex min-w-[20px] justify-center rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-1.5 py-0.5 text-[10px] font-semibold leading-4 text-[var(--color-text-secondary)]";
  return (
    <span
      title={label}
      aria-label={label}
      className={badgeClass}
      data-pending-state={indicator.state}
      data-pending-tone={tone}
    >
      {indicator.text}
    </span>
  );
}

/** The same dot as Chet's: something new to read, nothing to answer. Unlabelled, its key says so. */
export function NewsDot({ className, label }: { className?: string; label?: string }) {
  return (
    <span
      {...(label ? { role: "img", "aria-label": label, title: label } : { "aria-hidden": true })}
      data-group-news=""
      className={classNames("h-2 w-2 rounded-full bg-[var(--color-accent-primary)]", className)}
    />
  );
}

export function PhoneFilePendingIndicator() {
  const phone = useUIStore((state) => state.isSmallScreen);
  const total = usePendingTotal();
  return phone && total ? <PendingIndicatorText indicator={total} /> : null;
}

export function GroupPendingIndicator({
  groupId,
  collapsed = false,
}: {
  groupId: string;
  collapsed?: boolean;
}) {
  const context = useVisiblePendingSummary();
  const news = useGroupNews(groupId);
  const { t } = useTranslation("layout");
  if (!context) return null;
  const indicator = pendingIndicator(context.summaries[groupId]);
  if (!indicator) {
    if (!news) return null;
    return collapsed ? (
      <NewsDot className="absolute right-0.5 top-0.5" />
    ) : (
      <NewsDot className="block" label={t("newMessageForYou")} />
    );
  }
  return (
    <span className={collapsed ? "absolute -right-1 -top-1" : undefined}>
      <PendingIndicatorText indicator={indicator} />
    </span>
  );
}
