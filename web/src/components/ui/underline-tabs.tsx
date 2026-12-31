import { useId, useLayoutEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { classNames } from "../../utils/classNames";
import { useScrollEdges } from "../../hooks/useScrollEdges";

export type UnderlineTab = {
  id: string;
  label: ReactNode;
  panelId?: string;
  disabledReason?: string;
};

function revealTabHorizontally(strip: HTMLDivElement, tab: HTMLElement) {
  if (strip.clientWidth === 0) return;
  const inset = Math.min(24, strip.clientWidth / 4);
  const item = tab.getBoundingClientRect();
  const viewport = strip.getBoundingClientRect();
  if (item.left < viewport.left + inset) {
    strip.scrollLeft -= viewport.left + inset - item.left;
  } else if (item.right > viewport.right - inset) {
    strip.scrollLeft += item.right - viewport.right + inset;
  }
}

type UnderlineTabsProps = {
  ariaLabel: string;
  tabs: readonly UnderlineTab[];
  activeId: string;
  onChange: (id: string) => void;
  idBase?: string;
  activation?: "automatic" | "manual";
  /** Spread the tabs across the full width instead of sizing them to their labels. */
  fill?: boolean;
  /** Hide the divider when the surrounding header already draws one. */
  showDivider?: boolean;
  className?: string;
};

/** Shared secondary navigation: visible sections with one underline, not another segmented control. */
export function UnderlineTabs({
  ariaLabel,
  tabs,
  activeId,
  onChange,
  idBase,
  activation = "automatic",
  fill = false,
  showDivider = true,
  className,
}: UnderlineTabsProps) {
  const generatedId = useId();
  const stripRef = useRef<HTMLDivElement>(null);
  // A strip cut exactly between two tabs looks complete: shade the side that hides more.
  useScrollEdges(stripRef);
  const baseId = idBase ?? generatedId;
  const available = tabs.filter((tab) => !tab.disabledReason);
  const activeTab = available.find((tab) => tab.id === activeId) ?? available[0];

  const tabId = (id: string) => `${baseId}-tab-${id}`;
  const panelId = (tab: UnderlineTab) => tab.panelId ?? `${baseId}-panel-${tab.id}`;
  const focusTab = (id: string) => {
    requestAnimationFrame(() => {
      const tab = document.getElementById(tabId(id));
      tab?.focus({ preventScroll: true });
      if (tab && stripRef.current) revealTabHorizontally(stripRef.current, tab);
    });
  };

  const activeTabElementId = activeTab ? tabId(activeTab.id) : null;
  useLayoutEffect(() => {
    const strip = stripRef.current;
    if (!strip || !activeTabElementId) return;
    const revealActive = () => {
      const tab = document.getElementById(activeTabElementId);
      if (tab) revealTabHorizontally(strip, tab);
    };
    revealActive();
    const frame = requestAnimationFrame(revealActive);
    if (typeof ResizeObserver === "undefined") return () => cancelAnimationFrame(frame);
    const observer = new ResizeObserver(revealActive);
    observer.observe(strip);
    if (strip.firstElementChild) observer.observe(strip.firstElementChild);
    const tab = document.getElementById(activeTabElementId);
    if (tab) observer.observe(tab);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [activeTabElementId]);

  if (!activeTab) return null;

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    const focusedIndex = available.findIndex(
      (tab) => document.getElementById(tabId(tab.id)) === document.activeElement,
    );
    const activeIndex = available.findIndex((tab) => tab.id === activeTab.id);
    const currentIndex = focusedIndex >= 0 ? focusedIndex : activeIndex;
    const nextIndex =
      event.key === "ArrowRight"
        ? (currentIndex + 1) % available.length
        : event.key === "ArrowLeft"
          ? (currentIndex + available.length - 1) % available.length
          : event.key === "Home"
            ? 0
            : available.length - 1;
    const next = available[nextIndex];
    if (!next) return;
    event.preventDefault();
    if (activation === "automatic") onChange(next.id);
    focusTab(next.id);
  };

  return (
    <div
      ref={stripRef}
      data-scroll-edges
      className={classNames("overflow-x-auto scrollbar-hide", className)}
    >
      <div
        role="tablist"
        aria-label={ariaLabel}
        data-underline-tabs
        className={classNames(
          "min-w-full",
          showDivider && "border-b border-[var(--glass-border-subtle)]",
          fill ? "flex" : "inline-flex items-end gap-1",
        )}
      >
        {tabs.map((tab) => {
          const selected = tab.id === activeTab.id;
          const disabled = Boolean(tab.disabledReason);
          return (
            <button
              key={tab.id}
              id={tabId(tab.id)}
              type="button"
              role="tab"
              aria-selected={selected}
              aria-disabled={disabled || undefined}
              aria-controls={panelId(tab)}
              title={tab.disabledReason}
              tabIndex={selected ? 0 : -1}
              onClick={disabled ? undefined : () => onChange(tab.id)}
              onKeyDown={disabled ? undefined : handleKeyDown}
              className={classNames(
                "min-h-9 shrink-0 whitespace-nowrap border-b-2 px-3 py-2 text-sm font-medium focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-border-focus)] pointer-coarse:min-h-11",
                fill ? "min-w-0 flex-1" : "",
                selected
                  ? "border-[var(--color-text-primary)] text-[var(--color-text-primary)]"
                  : "border-transparent text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]",
                disabled ? "opacity-45" : "",
              )}
            >
              {typeof tab.label === "string" ? (
                <span className="inline-block">{tab.label}</span>
              ) : (
                tab.label
              )}
            </button>
          );
        })}
      </div>
    </div>
  );
}
