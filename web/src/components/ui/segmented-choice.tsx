import { useRef } from "react";
import { classNames } from "../../utils/classNames";

export type SegmentedOption<Value> = { value: Value; label: string; title?: string };

/**
 * A segmented radio group: every option is visible and one tap applies it.
 * Arrow keys move the selection, as in any radio group.
 */
export function SegmentedChoice<Value extends string | number>({
  value,
  options,
  onChange,
  labelledBy,
  ariaLabel,
  fill = true,
  kind = "switch",
  disabled = false,
  ...rest
}: {
  value: Value;
  options: SegmentedOption<Value>[];
  onChange: (value: Value) => void;
  labelledBy?: string;
  ariaLabel?: string;
  /** Spread the segments across the full width instead of sizing them to their labels. */
  fill?: boolean;
  /**
   * "value" sets a setting and is drawn as separate radio-mark keys. "switch" is a compact
   * switch or filter whose keys share edges, the chosen one pressed.
   */
  kind?: "switch" | "value";
  disabled?: boolean;
} & Record<`data-${string}`, string | undefined>) {
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const selected = options.findIndex((option) => option.value === value);
  const move = (index: number) => {
    const next = (index + options.length) % options.length;
    onChange(options[next].value);
    buttons.current[next]?.focus();
  };
  return (
    <div
      role="radiogroup"
      aria-labelledby={labelledBy}
      aria-label={ariaLabel}
      aria-disabled={disabled || undefined}
      data-segmented-choice={kind === "switch" ? (fill ? "" : "wrap") : undefined}
      data-value-choice={kind === "value" ? (fill ? "" : "wrap") : undefined}
      {...rest}
      className={classNames(
        "rounded-[10px] bg-[var(--glass-tab-bg)] p-[3px]",
        fill ? "grid" : "inline-flex max-w-full flex-wrap",
      )}
      style={
        fill ? { gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` } : undefined
      }
    >
      {options.map((option, index) => {
        const checked = index === selected;
        return (
          <button
            key={String(option.value)}
            ref={(element) => {
              buttons.current[index] = element;
            }}
            type="button"
            role="radio"
            aria-checked={checked}
            title={option.title}
            disabled={disabled}
            tabIndex={checked || (selected < 0 && index === 0) ? 0 : -1}
            onClick={() => {
              if (!checked) onChange(option.value);
            }}
            onKeyDown={(event) => {
              if (event.key === "ArrowRight" || event.key === "ArrowDown") {
                event.preventDefault();
                move(index + 1);
              } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
                event.preventDefault();
                move(index - 1);
              }
            }}
            className={classNames(
              "min-w-0 rounded-lg px-3 text-[13px] transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)] disabled:opacity-50",
              // Filled choices stay on one row; wrapping choices allow long localized labels
              // to break onto a second line instead of clipping on narrow screens.
              fill
                ? "h-[30px] truncate pointer-fine:h-8 pointer-coarse:h-10"
                : "inline-flex min-h-[30px] max-w-full flex-auto items-center justify-center py-1 text-center leading-snug whitespace-normal [overflow-wrap:anywhere] pointer-fine:min-h-8 pointer-coarse:min-h-10",
              checked
                ? "bg-[var(--color-bg-primary)] font-semibold text-[var(--color-text-primary)] shadow-[0_1px_2px_rgba(24,24,27,0.08),0_0_0_1px_rgba(24,24,27,0.04)]"
                : "text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]",
            )}
          >
            {fill ? (
              // A filled choice truncates on the button; the inline-block span keeps the
              // ellipsis and lets the press sink reach the label.
              <span className="inline-block max-w-full truncate">{option.label}</span>
            ) : (
              <span>{option.label}</span>
            )}
          </button>
        );
      })}
    </div>
  );
}
