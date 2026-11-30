import * as React from "react";
import * as DialogPrimitive from "@radix-ui/react-dialog";

import { CloseIcon } from "../Icons";
import { cn } from "@/lib/utils";
import { useScrimEntry } from "./useScrimEntry";

const Dialog = DialogPrimitive.Root;
const DialogTrigger = DialogPrimitive.Trigger;
const DialogPortal = DialogPrimitive.Portal;
const DialogClose = DialogPrimitive.Close;

const DialogOverlay = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Overlay>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Overlay>
>(({ className, ...props }, ref) => {
  const scrimRef = useScrimEntry<HTMLDivElement>();
  const setRef = React.useCallback(
    (node: HTMLDivElement | null) => {
      scrimRef.current = node;
      // A forwarded callback may return a cleanup; React then calls it instead of null.
      if (typeof ref === "function") return ref(node);
      if (ref) ref.current = node;
    },
    [ref, scrimRef],
  );
  return (
    <DialogPrimitive.Overlay
      ref={setRef}
      className={cn("fixed inset-0 z-[1000] glass-overlay", className)}
      {...props}
    />
  );
});
DialogOverlay.displayName = DialogPrimitive.Overlay.displayName;

type AutoFocusHandlers = Pick<
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Content>,
  "onOpenAutoFocus" | "onCloseAutoFocus"
>;

// Dialogs opened from state have no Radix Trigger, so Radix would drop focus on <body> when closing.
// Content must not use autoFocus: the opener is read when Radix starts its own initial focus.
function useReturnFocus({ onOpenAutoFocus, onCloseAutoFocus }: AutoFocusHandlers) {
  const openerRef = React.useRef<HTMLElement | null>(null);
  return {
    onOpenAutoFocus: (event: Event) => {
      const active = document.activeElement;
      openerRef.current =
        active instanceof HTMLElement &&
        active !== document.body &&
        !(event.target instanceof Node && event.target.contains(active))
          ? active
          : null;
      onOpenAutoFocus?.(event);
    },
    onCloseAutoFocus: (event: Event) => {
      onCloseAutoFocus?.(event);
      const opener = openerRef.current;
      openerRef.current = null;
      if (event.defaultPrevented || !opener?.isConnected) return;
      event.preventDefault();
      opener.focus();
    },
  } satisfies AutoFocusHandlers;
}

type DialogContentProps = React.ComponentPropsWithoutRef<typeof DialogPrimitive.Content>;

const DialogContent = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Content>,
  DialogContentProps
>(({ className, children, ...props }, ref) => {
  const ariaDescribedBy = props["aria-describedby"];
  const returnFocus = useReturnFocus(props);
  return (
    <DialogPortal>
      <DialogOverlay />
      <DialogPrimitive.Content
        ref={ref}
        aria-describedby={ariaDescribedBy}
        // pointer-events-auto: Radix turns pointer events off on <body> a frame before it gives
        // the open layer its own inline value, so without it the first frame's clicks reach the
        // overlay. A lower layer's inline none still wins.
        className={cn(
          "!fixed left-1/2 top-1/2 z-[1001] pointer-events-auto flex w-[min(calc(100vw-1rem),40rem)] max-h-[calc(100dvh-1rem)] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-2xl border shadow-2xl glass-modal",
          className,
        )}
        {...props}
        {...returnFocus}
      >
        {children}
        <DialogPrimitive.Close className="absolute right-4 top-4 rounded-md p-1 text-[var(--color-text-muted)] transition-colors hover:text-[var(--color-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45">
          <CloseIcon className="h-4 w-4" />
          <span className="sr-only">Close</span>
        </DialogPrimitive.Close>
      </DialogPrimitive.Content>
    </DialogPortal>
  );
});
DialogContent.displayName = DialogPrimitive.Content.displayName;

const DialogSheetContent = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Content>
>(({ className, children, style, ...props }, ref) => {
  const ariaDescribedBy = props["aria-describedby"];
  const returnFocus = useReturnFocus(props);
  return (
    <DialogPortal>
      <DialogOverlay className="z-[1000]" />
      <DialogPrimitive.Content
        ref={ref}
        aria-describedby={ariaDescribedBy}
        className={cn(
          "!fixed right-0 z-[1001] pointer-events-auto flex w-[min(96vw,88rem)] max-w-none flex-col overflow-hidden rounded-none border-l p-3 pt-12 shadow-2xl glass-modal sm:w-[min(92vw,88rem)] sm:rounded-l-3xl sm:rounded-r-none",
          className,
        )}
        style={{ top: 0, right: 0, bottom: 0, height: "100dvh", ...style }}
        {...props}
        {...returnFocus}
      >
        {children}
        <DialogPrimitive.Close className="absolute right-4 top-4 rounded-md p-1 text-[var(--color-text-muted)] transition-colors hover:text-[var(--color-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45">
          <CloseIcon className="h-4 w-4" />
          <span className="sr-only">Close</span>
        </DialogPrimitive.Close>
      </DialogPrimitive.Content>
    </DialogPortal>
  );
});
DialogSheetContent.displayName = "DialogSheetContent";

const DialogHeader = ({ className, ...props }: React.HTMLAttributes<HTMLDivElement>) => (
  <div className={cn("flex flex-col space-y-1.5", className)} {...props} />
);

const DialogFooter = ({ className, ...props }: React.HTMLAttributes<HTMLDivElement>) => (
  <div
    className={cn("flex flex-col-reverse gap-2 sm:flex-row sm:justify-end", className)}
    {...props}
  />
);

const DialogTitle = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Title>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Title>
>(({ className, ...props }, ref) => (
  <DialogPrimitive.Title
    ref={ref}
    className={cn("text-lg font-semibold text-[var(--color-text-primary)]", className)}
    {...props}
  />
));
DialogTitle.displayName = DialogPrimitive.Title.displayName;

const DialogDescription = React.forwardRef<
  React.ElementRef<typeof DialogPrimitive.Description>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Description>
>(({ className, ...props }, ref) => (
  <DialogPrimitive.Description
    ref={ref}
    className={cn("text-sm text-[var(--color-text-muted)]", className)}
    {...props}
  />
));
DialogDescription.displayName = DialogPrimitive.Description.displayName;

export {
  Dialog,
  DialogPortal,
  DialogOverlay,
  DialogTrigger,
  DialogClose,
  DialogContent,
  DialogSheetContent,
  DialogHeader,
  DialogFooter,
  DialogTitle,
  DialogDescription,
};
