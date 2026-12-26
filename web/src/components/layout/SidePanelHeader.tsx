import type { ComponentPropsWithRef, ReactNode } from "react";
import { X } from "lucide-react";
import { LcdIcon } from "../Icons";
import { classNames } from "../../utils/classNames";

export function SidePanelButton({
  title,
  className,
  ...props
}: ComponentPropsWithRef<"button"> & { title: string }) {
  return (
    <button
      type="button"
      title={title}
      aria-label={title}
      {...props}
      className={classNames(
        "flex h-8 w-8 max-sm:h-11 max-sm:w-11 shrink-0 items-center justify-center rounded-md text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 disabled:opacity-40 [&_svg]:h-4 [&_svg]:w-4",
        className,
      )}
    />
  );
}

export function SidePanelHeader({
  title,
  subtitle,
  headingContent,
  children,
  onClose,
  closeLabel,
  closeBadge,
}: {
  title: string;
  subtitle?: string;
  headingContent?: ReactNode;
  children?: ReactNode;
  onClose?: () => void;
  closeLabel: string;
  closeBadge?: ReactNode;
}) {
  return (
    <div
      className={classNames(
        "flex min-h-11 shrink-0 gap-1 border-b border-[var(--glass-border-subtle)] px-2 py-1.5",
        // A heading with a second line (tabs over a path) keeps the keys on the first line.
        headingContent ? "items-start [&>button]:sm:mt-0.5" : "items-center",
      )}
      data-side-panel-header
    >
      <div className="min-w-0 flex-1 px-1">
        <h2
          className={headingContent ? "sr-only" : "truncate text-sm font-semibold"}
          title={headingContent ? undefined : title}
        >
          {title}
        </h2>
        {headingContent}
        {subtitle && (
          <p className="truncate text-xs text-[var(--color-text-tertiary)]" title={subtitle}>
            {subtitle}
          </p>
        )}
      </div>
      {children}
      {onClose && (
        <SidePanelButton title={closeLabel} onClick={onClose} className="relative">
          <LcdIcon icon={X} glyph="close" />
          {closeBadge && <span className="absolute -top-1 -right-1 flex">{closeBadge}</span>}
        </SidePanelButton>
      )}
    </div>
  );
}
