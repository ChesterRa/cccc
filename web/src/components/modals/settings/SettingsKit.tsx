// Shared building blocks for every settings page: a titled page, grouped sections,
// "label left, control right" rows, a switch, a compact number field and a
// sticky save bar. Pages compose these instead of styling their own layout.
import { useId, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { classNames } from "../../../utils/classNames";
import { Switch } from "../../ui/switch";
import { formatDuration } from "./automationUtils";
import { primaryButtonClass } from "./types";

export function SettingsPage({
  title,
  description,
  actions,
  children,
  footer,
}: {
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  /** Usually a SettingsSaveBar; it sticks to the bottom of the scrolling page. */
  footer?: ReactNode;
}) {
  const heading = (
    <>
      <h2
        className="text-xl font-semibold text-[var(--color-text-primary)]"
        data-settings-page-title
      >
        {title}
      </h2>
      {description ? (
        <p className="mt-1.5 text-[13px] leading-6 text-[var(--color-text-secondary)]">
          {description}
        </p>
      ) : null}
    </>
  );
  return (
    <div
      className="@container/settings flex min-w-0 flex-col gap-5 [overflow-wrap:anywhere]"
      data-settings-page
    >
      <header className={actions ? "flex items-start justify-between gap-3" : undefined}>
        {actions ? <div className="min-w-0">{heading}</div> : heading}
        {actions}
      </header>
      {children}
      {footer}
    </div>
  );
}

export function SettingsCard({
  title,
  description,
  actions,
  tone = "default",
  children,
}: {
  title?: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  tone?: "default" | "danger";
  children?: ReactNode;
}) {
  const titleId = useId();
  const isSection = tone === "default";
  return (
    <section
      aria-labelledby={title ? titleId : undefined}
      data-settings-card={tone}
      className={classNames(
        "min-w-0",
        !isSection && "overflow-hidden rounded-[14px] border bg-[var(--color-bg-primary)]",
        !isSection &&
          (tone === "danger"
            ? "border-rose-200 dark:border-rose-500/30"
            : "border-[var(--glass-border-subtle)]"),
      )}
    >
      {title || actions ? (
        <div
          className={classNames(
            "flex flex-wrap items-center justify-between gap-3",
            isSection ? "pb-2" : "px-5 py-3.5",
            children ? "border-b border-[var(--glass-border-subtle)]" : "",
          )}
        >
          <div className="min-w-0 flex-1 basis-64">
            {title ? (
              <h3
                id={titleId}
                className={classNames(
                  "text-sm font-semibold",
                  tone === "danger"
                    ? "text-rose-700 dark:text-rose-300"
                    : "text-[var(--color-text-primary)]",
                )}
              >
                {title}
              </h3>
            ) : null}
            {description ? (
              <p className="mt-0.5 text-xs leading-5 text-[var(--color-text-muted)]">
                {description}
              </p>
            ) : null}
          </div>
          {actions ? (
            // Card actions are compact (32px) whatever button size the page passes in. They
            // never shrink beside the title, but max-w-full caps the group at the header's
            // width so a group that is wider wraps its buttons instead of being clipped.
            <div className="flex max-w-full shrink-0 flex-wrap gap-2 [&_button]:h-8 [&_button]:min-h-8 [&_button]:px-3 [&_button]:py-0 [&_button]:text-[13px]">
              {actions}
            </div>
          ) : null}
        </div>
      ) : null}
      {children ? (
        <div
          className={classNames(
            "divide-y divide-[var(--glass-border-subtle)]",
            isSection && "[&>[data-settings-row]]:px-0",
          )}
        >
          {children}
        </div>
      ) : null}
    </section>
  );
}

/** One setting: label and help on the left, its control on the right (stacked on narrow screens). */
export function SettingsRow({
  label,
  help,
  htmlFor,
  labelId,
  stacked = false,
  children,
}: {
  label: ReactNode;
  help?: ReactNode;
  /** The control's id, so clicking the label focuses it. */
  htmlFor?: string;
  /** Id for the label text, for controls that use aria-labelledby. */
  labelId?: string;
  /** Put the control under the label (wide editors and previews). */
  stacked?: boolean;
  children: ReactNode;
}) {
  return (
    <div
      className={classNames(
        "grid min-w-0 gap-2 px-5 py-3.5",
        // Two columns only when the page itself is wide enough (sidebar, padding and
        // text scaling all narrow it), never by window width alone.
        stacked
          ? ""
          : "@min-[600px]/settings:grid-cols-[minmax(0,220px)_minmax(0,1fr)] @min-[600px]/settings:items-start @min-[600px]/settings:gap-6 @min-[900px]/settings:grid-cols-[280px_minmax(0,1fr)]",
      )}
      data-settings-row={stacked ? "stacked" : "split"}
    >
      <div className="min-w-0 @min-[600px]/settings:pt-1.5">
        {htmlFor ? (
          <label
            id={labelId}
            htmlFor={htmlFor}
            className="text-[13px] font-medium text-[var(--color-text-primary)]"
          >
            {label}
          </label>
        ) : (
          <span id={labelId} className="text-[13px] font-medium text-[var(--color-text-primary)]">
            {label}
          </span>
        )}
        {help ? (
          <p className="mt-1 text-xs leading-5 text-[var(--color-text-muted)]">{help}</p>
        ) : null}
      </div>
      {/* At least the 36px the label offset assumes, so short controls (switch, text) centre on it. */}
      <div className="flex min-w-0 flex-wrap items-center gap-2 @min-[600px]/settings:min-h-9">
        {children}
      </div>
    </div>
  );
}

export function SettingsSwitch({
  checked,
  onChange,
  labelledBy,
  disabled = false,
  busy = false,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  labelledBy: string;
  disabled?: boolean;
  /** A save is running: ignore changes but keep focus, which a disabled input would drop. */
  busy?: boolean;
}) {
  return (
    <Switch
      checked={checked}
      aria-checked={checked}
      aria-labelledby={labelledBy}
      aria-busy={busy || undefined}
      aria-disabled={busy || undefined}
      disabled={disabled}
      onChange={(event) => {
        if (!busy) onChange(event.currentTarget.checked);
      }}
    />
  );
}

/** A number field sized to its content, with the duration it means beside it. */
export function SettingsNumberInput({
  id,
  value,
  onChange,
  min = 0,
  max,
  disabled = false,
  showDuration = false,
}: {
  id: string;
  value: number;
  onChange: (value: number) => void;
  min?: number;
  max?: number;
  disabled?: boolean;
  /** Seconds: show the value as a readable duration next to the field. */
  showDuration?: boolean;
}) {
  const { t } = useTranslation("settings");
  // While it is being edited the field shows what was typed, so a caller that
  // falls back to a default cannot put that default under the cursor and have
  // the next digits appended to it. An emptied field stands for the number it
  // had before the edit, at once: saving from the keyboard must not store the
  // last digit that was on the way out.
  const [draft, setDraft] = useState<string | null>(null);
  const before = useRef<number | null>(null);
  return (
    <>
      <input
        id={id}
        type="number"
        min={min}
        max={max}
        value={draft ?? value}
        disabled={disabled}
        onChange={(event) => {
          const text = event.target.value;
          before.current ??= value;
          setDraft(text);
          const typed = text.trim() === "" ? before.current : Number(text);
          if (typed !== null && Number.isFinite(typed)) onChange(typed);
        }}
        onBlur={() => {
          before.current = null;
          setDraft(null);
        }}
        className="glass-input h-9 w-28 rounded-[9px] px-2.5 text-[13px] pointer-fine:text-sm text-[var(--color-text-primary)] disabled:cursor-not-allowed disabled:opacity-50"
      />
      {showDuration ? (
        <span className="font-mono text-xs text-[var(--color-text-muted)]">
          {formatDuration(value, t)}
        </span>
      ) : null}
    </>
  );
}

/** The page's save action, kept in view at the bottom of the scrolling page. */
export function SettingsSaveBar({
  label,
  busy,
  onSave,
  hint,
  actions,
  disabled = false,
}: {
  label: ReactNode;
  busy: boolean;
  onSave: () => void;
  hint?: ReactNode;
  /** Related actions such as discarding a draft or saving a Runtime Profile. */
  actions?: ReactNode;
  /** Nothing to save, or another action runs; unlike busy, keeps the label. */
  disabled?: boolean;
}) {
  const { t } = useTranslation("settings");
  return (
    <div
      className="sticky bottom-0 z-10 -mx-1 flex flex-wrap items-center justify-end gap-3 border-t border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)]/95 px-1 py-3 backdrop-blur"
      data-settings-save-bar
    >
      {hint ? (
        <span className="mr-auto text-[13px] text-[var(--color-text-secondary)]">{hint}</span>
      ) : null}
      {actions}
      <button
        type="button"
        onClick={onSave}
        disabled={busy || disabled}
        className={primaryButtonClass(busy)}
      >
        {busy ? t("common:saving") : label}
      </button>
    </div>
  );
}

/** A note inside a page: a migration warning, a failure, or guidance that needs to stand
 * out. It is one line of words, not a box; a warning or a failure puts a small mark of its
 * tone before them. */
export function SettingsNotice({
  tone = "info",
  role = tone === "error" ? "alert" : undefined,
  className,
  action,
  children,
}: {
  tone?: "info" | "warning" | "error";
  /** Use null for a static error that should not be announced as an alert. */
  role?: "alert" | "status" | null;
  className?: string;
  /** A button that resolves the note, kept beside the text (below it when narrow). */
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div
      role={role ?? undefined}
      data-settings-notice={tone}
      className={classNames(
        "flex min-w-0 flex-wrap items-center gap-x-4 gap-y-2 py-0.5 text-[13px] leading-5 text-[var(--color-text-primary)]",
        className,
      )}
    >
      <div className="flex min-w-0 flex-1 basis-60 items-start gap-2">
        {tone === "info" ? null : (
          <span
            aria-hidden="true"
            data-status-dot={tone === "error" ? "failed" : "attention"}
            className="mt-[7px] h-1.5 w-1.5 shrink-0"
          />
        )}
        <div className="min-w-0 flex-1">{children}</div>
      </div>
      {action ? (
        <div className="flex max-w-full shrink-0 flex-wrap gap-2 [&_button]:h-8 [&_button]:min-h-8 [&_button]:px-3 [&_button]:py-0 [&_button]:text-[13px]">
          {action}
        </div>
      ) : null}
    </div>
  );
}
