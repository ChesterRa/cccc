import type { HTMLAttributes, ReactNode } from "react";
import { classNames } from "../../utils/classNames";

/**
 * The first line of a message row: sender, recipients or a kind label, and the time at the end.
 * Search results and the Attachments list use the same line.
 */
export function MessageRowHeader({
  sender,
  kindLabel,
  recipients,
  time,
  fullTime,
  hideTimeOnHover = false,
  trailing,
}: {
  sender: string;
  /** Shown in place of the recipients, for an event that has none, such as a notice. */
  kindLabel?: string;
  recipients: string[];
  time: string;
  fullTime: string;
  /** Row actions take the time's place on hover and focus; a long date must not show around them. */
  hideTimeOnHover?: boolean;
  /** A control that ends the line, after the time. */
  trailing?: ReactNode;
}) {
  return (
    <span className="flex min-w-0 items-baseline gap-1.5 text-xs">
      <span className="truncate font-semibold text-[var(--color-text-primary)]">{sender}</span>
      {kindLabel ? (
        <span className="shrink-0 text-[var(--color-text-tertiary)]">{kindLabel}</span>
      ) : recipients.length ? (
        <span className="min-w-0 truncate text-[var(--color-text-tertiary)]">
          → {recipients.join(", ")}
        </span>
      ) : null}
      <span
        className={classNames(
          "ml-auto shrink-0 pl-2 font-mono text-[11px] text-[var(--color-text-muted)]",
          hideTimeOnHover && "group-focus-within:invisible group-hover:invisible",
        )}
        title={fullTime}
      >
        {time}
      </span>
      {trailing}
    </span>
  );
}

/** Two lines of a message's text, whitespace collapsed by the caller. */
export function MessageRowSnippet({
  children,
  ...rest
}: { children: ReactNode } & HTMLAttributes<HTMLSpanElement>) {
  return (
    <span
      {...rest}
      className="mt-0.5 line-clamp-2 break-words text-sm leading-snug text-[var(--color-text-primary)]"
    >
      {children}
    </span>
  );
}
