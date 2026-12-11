import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactElement,
  type ReactNode,
  type Ref,
} from "react";
import { defaultFilter } from "cmdk";
import { CheckIcon, ComboboxCaretIcon } from "@/components/Icons";

import { cn } from "@/lib/utils";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";

export type GroupComboboxItem = {
  value: string;
  label: string;
  description?: string;
  /** The section heading. */
  group?: string;
  /** Tells apart sections whose headings read the same; defaults to the heading. */
  groupKey?: string;
  keywords?: string[];
  disabled?: boolean;
  /** Shown before the label, e.g. an avatar. */
  icon?: ReactNode;
};

interface GroupComboboxProps {
  items: GroupComboboxItem[];
  value: string;
  onChange: (nextValue: string) => void;
  disabled?: boolean;
  placeholder: string;
  searchPlaceholder: string;
  emptyText: string;
  ariaLabel: string;
  triggerClassName?: string;
  contentClassName?: string;
  descriptionClassName?: string;
  caretClassName?: string;
  searchable?: boolean;
  matchTriggerWidth?: boolean;
  wrapOptionLabels?: boolean;
  /** A trigger of the caller's own, e.g. an icon key, in place of the label and caret. */
  trigger?: ReactElement;
  /** Told when the list opens or closes, e.g. to refresh its items. */
  onOpenChange?: (open: boolean) => void;
  /** A line above the options, e.g. that the list could not be refreshed. */
  notice?: ReactNode;
}

export function GroupCombobox({
  items,
  value,
  onChange,
  disabled = false,
  placeholder,
  searchPlaceholder,
  emptyText,
  ariaLabel,
  triggerClassName,
  contentClassName,
  descriptionClassName,
  caretClassName,
  searchable = true,
  matchTriggerWidth = false,
  wrapOptionLabels = false,
  trigger,
  onOpenChange,
  notice,
}: GroupComboboxProps) {
  const [open, setOpenState] = useState(false);
  const setOpen = (next: boolean) => {
    setOpenState(next);
    onOpenChange?.(next);
  };
  // A list that becomes disabled while open closes, so it cannot act on a state that has moved.
  useEffect(() => {
    if (disabled) setOpenState(false);
  }, [disabled]);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const [triggerWidth, setTriggerWidth] = useState<number | null>(null);

  const selectedItem = useMemo(
    () => items.find((item) => item.value === value) ?? null,
    [items, value],
  );
  const triggerLabel = selectedItem?.label || placeholder;
  const isDisabled = disabled || items.length === 0;

  useLayoutEffect(() => {
    if (!matchTriggerWidth || !open) return;
    const node = triggerRef.current;
    if (!node) return;

    const syncWidth = () => {
      const nextWidth = node.getBoundingClientRect().width;
      setTriggerWidth(nextWidth > 0 ? nextWidth : null);
    };

    syncWidth();
    window.addEventListener("resize", syncWidth);
    return () => {
      window.removeEventListener("resize", syncWidth);
    };
  }, [matchTriggerWidth, open]);

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        {trigger ?? (
          <button
            ref={triggerRef}
            type="button"
            role="combobox"
            aria-expanded={open}
            aria-label={ariaLabel}
            disabled={isDisabled}
            className={cn(
              "flex items-center justify-between gap-2 rounded-xl transition-colors outline-none",
              "disabled:cursor-not-allowed disabled:opacity-60",
              "focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]/40 focus-visible:ring-offset-0",
              triggerClassName,
            )}
          >
            <span className="min-w-0 truncate text-left">{triggerLabel}</span>
            <ComboboxCaretIcon className={cn("h-3.5 w-3.5 shrink-0 opacity-70", caretClassName)} />
          </button>
        )}
      </PopoverTrigger>
      <PopoverContent
        align="start"
        data-lcd-floating
        onOpenAutoFocus={(event) => {
          // With no search input, put focus inside cmdk so its arrow-key and
          // Enter handling can run. The list also exposes its active option.
          if (!searchable && listRef.current) {
            event.preventDefault();
            listRef.current.focus();
          }
        }}
        style={matchTriggerWidth && triggerWidth ? { width: `${triggerWidth}px` } : undefined}
        className={cn(
          matchTriggerWidth
            ? "max-w-[min(100vw-1rem,48rem)] p-0"
            : "w-[var(--radix-popover-trigger-width)] min-w-[14rem] max-w-[min(22rem,calc(100vw-1rem))] p-0",
          contentClassName,
        )}
      >
        <GroupComboboxList
          items={items}
          value={value}
          onSelect={(nextValue) => {
            onChange(nextValue);
            setOpen(false);
          }}
          searchable={searchable}
          searchPlaceholder={searchPlaceholder}
          emptyText={emptyText}
          ariaLabel={ariaLabel}
          descriptionClassName={descriptionClassName}
          wrapOptionLabels={wrapOptionLabels}
          notice={notice}
          listRef={listRef}
        />
      </PopoverContent>
    </Popover>
  );
}

/**
 * The searchable, sectioned option list of a GroupCombobox, for placing the same list in a
 * sheet or panel instead of a popover.
 */
export function GroupComboboxList({
  items,
  value,
  onSelect,
  searchable = true,
  searchPlaceholder,
  emptyText,
  ariaLabel,
  descriptionClassName,
  wrapOptionLabels = false,
  notice,
  listRef,
  className,
  listClassName,
}: {
  items: GroupComboboxItem[];
  value: string;
  onSelect: (nextValue: string) => void;
  searchable?: boolean;
  searchPlaceholder: string;
  emptyText: string;
  ariaLabel: string;
  descriptionClassName?: string;
  wrapOptionLabels?: boolean;
  notice?: ReactNode;
  listRef?: Ref<HTMLDivElement>;
  className?: string;
  /** A list embedded in a panel that already scrolls can give up its own scroll area. */
  listClassName?: string;
}) {
  const groups = useMemo(() => {
    const result = new Map<string, { heading: string; items: GroupComboboxItem[] }>();
    for (const item of items) {
      const key = item.groupKey ?? item.group ?? "";
      const group = result.get(key) || { heading: item.group || "", items: [] };
      group.items.push(item);
      result.set(key, group);
    }
    return [...result.entries()];
  }, [items]);

  return (
    <Command
      className={className}
      filter={(value, search, keywords) => defaultFilter(value.slice(1, -1), search, keywords)}
    >
      {searchable ? <CommandInput placeholder={searchPlaceholder} /> : null}
      {notice}
      <CommandList ref={listRef} label={ariaLabel} className={listClassName}>
        <CommandEmpty>{emptyText}</CommandEmpty>
        {groups.map(([key, group]) => (
          <CommandGroup key={key} heading={group.heading || undefined}>
            {group.items.map((item) => {
              const selected = item.value === value;
              return (
                <CommandItem
                  key={item.value}
                  // cmdk reserves the empty value and trims values. Wrap
                  // ours so empty strings and whitespace stay distinct.
                  value={`=${item.value}=`}
                  disabled={item.disabled}
                  keywords={[item.label, item.description || "", ...(item.keywords || [])]}
                  className={wrapOptionLabels ? "items-start" : undefined}
                  onSelect={() => {
                    if (item.disabled) return;
                    onSelect(item.value);
                  }}
                >
                  <CheckIcon
                    size={24}
                    absoluteStrokeWidth={false}
                    className={cn(
                      "h-4 w-4 shrink-0",
                      wrapOptionLabels && "mt-0.5",
                      selected ? "opacity-100" : "opacity-0",
                    )}
                  />
                  {item.icon ? (
                    <span className="flex shrink-0 items-center">{item.icon}</span>
                  ) : null}
                  <div className="min-w-0 flex-1">
                    <div
                      className={
                        wrapOptionLabels
                          ? "whitespace-normal break-words text-sm leading-5"
                          : "truncate text-sm"
                      }
                    >
                      {item.label}
                    </div>
                    {item.description ? (
                      <div
                        className={cn(
                          "truncate text-[11px] text-[var(--color-text-muted)]",
                          descriptionClassName,
                        )}
                      >
                        {item.description}
                      </div>
                    ) : null}
                  </div>
                </CommandItem>
              );
            })}
          </CommandGroup>
        ))}
      </CommandList>
    </Command>
  );
}
