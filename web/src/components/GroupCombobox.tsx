import { useLayoutEffect, useMemo, useRef, useState } from "react";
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
  group?: string;
  keywords?: string[];
  disabled?: boolean;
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
}: GroupComboboxProps) {
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const [triggerWidth, setTriggerWidth] = useState<number | null>(null);

  const selectedItem = useMemo(
    () => items.find((item) => item.value === value) ?? null,
    [items, value],
  );
  const triggerLabel = selectedItem?.label || placeholder;
  const isDisabled = disabled || items.length === 0;
  const groups = useMemo(() => {
    const result = new Map<string, GroupComboboxItem[]>();
    for (const item of items) {
      const key = item.group || "";
      const group = result.get(key) || [];
      group.push(item);
      result.set(key, group);
    }
    return [...result.entries()];
  }, [items]);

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
        <Command
          filter={(value, search, keywords) => defaultFilter(value.slice(1, -1), search, keywords)}
        >
          {searchable ? <CommandInput placeholder={searchPlaceholder} /> : null}
          <CommandList ref={listRef} label={ariaLabel}>
            <CommandEmpty>{emptyText}</CommandEmpty>
            {groups.map(([group, groupItems]) => (
              <CommandGroup key={group} heading={group || undefined}>
                {groupItems.map((item) => {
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
                        onChange(item.value);
                        setOpen(false);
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
      </PopoverContent>
    </Popover>
  );
}
