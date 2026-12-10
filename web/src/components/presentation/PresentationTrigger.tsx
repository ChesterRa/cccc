import { useMemo, type Ref } from "react";
import { useTranslation } from "react-i18next";
import type { GroupPresentation } from "../../types";
import { classNames } from "../../utils/classNames";
import { BookmarkIcon } from "../Icons";
import { ensurePresentation } from "../../utils/presentation";

export function PresentationTrigger({
  ref,
  presentation,
  attentionSlots,
  isDark,
  onOpen,
  isOpen = false,
  mobile = false,
  className,
}: {
  ref?: Ref<HTMLButtonElement>;
  presentation: GroupPresentation | null;
  attentionSlots: Record<string, boolean>;
  isDark: boolean;
  onOpen: () => void;
  isOpen?: boolean;
  mobile?: boolean;
  /** Extra classes for the key itself, e.g. to hide it at a width. */
  className?: string;
}) {
  const { t } = useTranslation("chat");
  const highlightedSlot = useMemo(() => {
    const normalized = ensurePresentation(presentation);
    return (
      normalized.slots.find((slot) => slot.slot_id === normalized.highlight_slot_id && slot.card) ||
      normalized.slots.find((slot) => slot.card) ||
      null
    );
  }, [presentation]);
  const hasAttention = Object.keys(attentionSlots).length > 0;
  const title = String(highlightedSlot?.card?.title || "").trim();
  const accessibleLabel = isOpen
    ? t("presentationCloseDockAction")
    : highlightedSlot
      ? t("presentationMobileOpenHighlighted", {
          index: highlightedSlot.index,
          title,
          defaultValue: `Open Presentation, slot ${highlightedSlot.index}: ${title}`,
        })
      : t("presentationOpenDockAction", { defaultValue: "Open presentation" });

  return (
    <button
      ref={ref}
      type="button"
      onClick={onOpen}
      className={classNames(
        "relative flex shrink-0 items-center justify-center gap-1.5 rounded-md px-2 text-sm font-medium hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2 focus-visible:outline-offset-2",
        mobile ? "h-[44px] w-[44px]" : "h-8 w-8 pointer-coarse:h-10 pointer-coarse:w-10",
        isOpen
          ? "bg-[var(--color-bg-primary)] text-[var(--color-text-primary)] ring-1 ring-inset ring-[var(--glass-tab-border-active)]"
          : "text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]",
        hasAttention &&
          (isDark
            ? "presentation-slot-attention presentation-slot-attention-dark"
            : "presentation-slot-attention presentation-slot-attention-light"),
        className,
      )}
      aria-label={accessibleLabel}
      title={accessibleLabel}
      data-mobile-presentation-trigger={mobile ? "true" : undefined}
      data-group-presentation-trigger
      aria-expanded={isOpen}
    >
      <BookmarkIcon size={18} strokeWidth={1.25} className="shrink-0" aria-hidden="true" />
      {hasAttention ? (
        <span
          data-status-dot="active"
          className={classNames(
            "absolute right-1 top-1 h-2 w-2 rounded-full",
            isDark ? "bg-cyan-200" : "bg-cyan-500",
          )}
          aria-hidden="true"
        />
      ) : null}
    </button>
  );
}
