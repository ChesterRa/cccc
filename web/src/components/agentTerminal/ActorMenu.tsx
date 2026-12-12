import { useRef, useState, type ReactNode } from "react";
import { Popover, PopoverContent, PopoverTrigger } from "../ui/popover";
import { VoiceMoreIcon } from "../Icons";

/** A menu row; `dialog` marks an action that opens a dialog, which takes the focus. */
export type ActorMenuRun = (action: () => void, dialog?: boolean) => void;

export const actorMenuItemClass =
  "flex min-h-8 w-full items-center rounded-md px-2 py-1.5 text-left text-xs hover:bg-[var(--glass-tab-bg)] disabled:opacity-35 focus-visible:outline-2";

/**
 * The ⋯ menu of an agent: a member's tile and Chet's head open the same one. Escape and Tab stay
 * inside it, so they do not reach a dialog or terminal around it.
 */
export function ActorMenu({
  label,
  title,
  triggerText,
  disabled,
  triggerClassName,
  badge,
  children,
}: {
  /** Names the trigger and the menu. */
  label: string;
  /** The menu's first line. */
  title?: string;
  triggerText?: string;
  disabled?: boolean;
  triggerClassName: string;
  /** Drawn on the trigger, such as an unread mark. */
  badge?: ReactNode;
  children: (run: ActorMenuRun) => ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const openingDialog = useRef(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const run: ActorMenuRun = (action, dialog = false) => {
    openingDialog.current = dialog;
    // Give the dialog a stable return target before this menu unmounts.
    if (dialog) triggerRef.current?.focus();
    setOpen(false);
    action();
  };
  return (
    <Popover
      open={open}
      onOpenChange={(value) => {
        openingDialog.current = false;
        setOpen(value);
      }}
    >
      <PopoverTrigger asChild>
        <button
          ref={triggerRef}
          type="button"
          disabled={disabled}
          className={`${triggerClassName} relative`}
          data-lcd-key
          title={label}
          aria-label={label}
        >
          {triggerText}
          <VoiceMoreIcon size={15} />
          {badge}
        </button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        sideOffset={4}
        className="w-48 max-h-[min(440px,70vh,var(--radix-popover-content-available-height))] rounded-xl p-1.5"
        data-lcd-menu
        aria-label={label}
        onEscapeKeyDown={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.key === "Tab") event.stopPropagation();
        }}
        onCloseAutoFocus={(event) => {
          if (openingDialog.current) event.preventDefault();
        }}
      >
        {title ? (
          <div className="truncate border-b border-[var(--glass-border-subtle)] px-2 py-1.5 text-xs font-semibold">
            {title}
          </div>
        ) : null}
        {children(run)}
      </PopoverContent>
    </Popover>
  );
}
