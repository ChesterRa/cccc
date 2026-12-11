import type { CSSProperties, ReactNode, Ref } from "react";
import { CloseIcon } from "../Icons";
import { useScrimEntry } from "../ui/useScrimEntry";
import { getModalOverlayStyle } from "./modalOverlayStyle";

export type ModalAnchor = {
  left: number;
  bottom: number;
  maxWidth: number;
  maxHeight: number;
  /** A width the panel takes instead of its class's, still within maxWidth. */
  width?: number;
  /** A part of the page that stays live under the clear scrim, such as the entries beside it. */
  passThrough?: { left: number; top: number; right: number; bottom: number };
};

interface ModalFrameProps {
  isOpen?: boolean;
  inline?: boolean;
  isDark: boolean;
  surface?: "glass" | "solid";
  onClose: () => void;
  titleId: string;
  title: ReactNode;
  closeAriaLabel: string;
  closeDisabled?: boolean;
  panelClassName: string;
  headerActions?: ReactNode;
  headerClassName?: string;
  /** Phone layouts read close → title → actions, like a navigation bar. */
  closeFirstOnMobile?: boolean;
  closeIcon?: ReactNode;
  footerActions?: ReactNode;
  floatingCloseClassName?: string;
  floatingCloseButtonClassName?: string;
  modalRef?: Ref<HTMLDivElement>;
  /**
   * Desktop panels that open from an entry at the sidebar's foot: placed above it at its left
   * edge, as the voice panel opens, without dimming the page. A click outside still closes it.
   * CSS pixels within this frame's overlay box, which follows the visible viewport.
   */
  anchor?: ModalAnchor | null;
  children: ReactNode;
}

export function ModalFrame({
  isOpen = true,
  inline = false,
  isDark: _isDark,
  surface = "glass",
  onClose,
  titleId,
  title,
  closeAriaLabel,
  closeDisabled = false,
  panelClassName,
  headerActions,
  headerClassName = "",
  closeFirstOnMobile = false,
  closeIcon,
  footerActions,
  floatingCloseClassName = "",
  floatingCloseButtonClassName = "",
  modalRef,
  anchor = null,
  children,
}: ModalFrameProps) {
  const hasHeaderContent = Boolean(title) || Boolean(headerActions);
  const anchored = Boolean(anchor) && !inline;
  // Inline, because glass-modal sets its position outside the utility layer.
  const anchorStyle: CSSProperties | undefined = anchor
    ? {
        position: "absolute",
        left: anchor.left,
        bottom: anchor.bottom,
        width: anchor.width,
        maxWidth: anchor.maxWidth,
        maxHeight: anchor.maxHeight,
      }
    : undefined;
  // The clear scrim leaves the pass-through area to the page below: a hole cut by clip-path takes
  // no pointer events, once the frame around it takes none either.
  const hole = anchored ? anchor?.passThrough : undefined;
  const scrimStyle: CSSProperties | undefined = hole
    ? {
        clipPath: `polygon(evenodd, 0 0, 100% 0, 100% 100%, 0 100%, 0 0, ${hole.left}px ${hole.top}px, ${hole.right}px ${hole.top}px, ${hole.right}px ${hole.bottom}px, ${hole.left}px ${hole.bottom}px, ${hole.left}px ${hole.top}px)`,
      }
    : undefined;
  // An inline frame (a tiled terminal) hides its scrim, and an anchored panel's is clear, so
  // neither counts as one.
  const scrimRef = useScrimEntry<HTMLDivElement>(isOpen && !inline && !anchored);

  const closeButtonElement = (
    <button
      type="button"
      onClick={onClose}
      disabled={closeDisabled}
      className={`flex min-h-10 min-w-10 max-sm:min-h-11 max-sm:min-w-11 items-center justify-center rounded-lg border border-[var(--color-border-primary)] bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] disabled:cursor-not-allowed disabled:opacity-50 ${floatingCloseButtonClassName}`}
      aria-label={closeAriaLabel}
      data-modal-close
    >
      {closeIcon || <CloseIcon className="h-4 w-4" aria-hidden="true" />}
    </button>
  );

  return (
    <div
      className={
        inline
          ? `relative flex h-full min-h-0 min-w-0 flex-col ${isOpen ? "" : "hidden"}`
          : `fixed inset-0 z-50 ${anchored ? "pointer-events-none" : "flex items-stretch justify-center p-0 sm:items-center sm:p-4"} ${
              // A window opens and closes at once: focus can enter it on the frame it
              // opens, and nothing stays on screen that no longer takes clicks. Only its
              // scrim fades in (useScrimEntry).
              isOpen ? "visible opacity-100" : "pointer-events-none invisible opacity-0"
            }`
      }
      style={getModalOverlayStyle({ inline })}
      aria-hidden={isOpen ? undefined : true}
      inert={!isOpen ? true : undefined}
    >
      <div
        ref={scrimRef}
        className={`${inline ? "hidden" : ""} absolute inset-0 ${anchored ? (isOpen ? "pointer-events-auto" : "") : "glass-overlay"} ${isOpen ? "opacity-100" : "opacity-0"}`}
        style={scrimStyle}
        onPointerDown={isOpen && !closeDisabled ? onClose : undefined}
        aria-hidden="true"
      />

      <div
        className={
          inline
            ? "relative flex h-full min-h-0 min-w-0 flex-col overflow-hidden"
            : `relative flex flex-col rounded-none border shadow-2xl ${surface === "solid" ? "sm:rounded-2xl overflow-hidden border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)]" : "sm:rounded-[28px] glass-modal"} ${panelClassName} ${
                isOpen ? "opacity-100" : "pointer-events-none opacity-0"
              } ${anchored && isOpen ? "pointer-events-auto" : ""}`
        }
        style={anchored ? anchorStyle : undefined}
        data-modal-anchored={anchored ? "" : undefined}
        ref={modalRef}
        role={inline ? undefined : "dialog"}
        aria-modal={!inline && isOpen ? "true" : undefined}
        aria-labelledby={titleId}
      >
        {hasHeaderContent ? (
          <div
            data-modal-header
            className={`flex flex-shrink-0 items-center justify-between gap-4 border-b safe-area-inset-top border-[var(--glass-border-subtle)] ${surface === "solid" ? "px-4 py-3 sm:px-5" : "px-5 py-4 sm:px-6 sm:py-5"} ${
              surface === "solid" ? "bg-[var(--color-bg-primary)]" : "bg-[var(--glass-panel-bg)]"
            } ${headerClassName}`}
          >
            <div id={titleId} className="min-w-0 flex-1 pr-3">
              {title}
            </div>
            <div className="flex flex-shrink-0 items-center gap-2">
              {headerActions}
              {closeFirstOnMobile ? null : closeButtonElement}
            </div>
            {closeFirstOnMobile ? (
              <div className="flex-shrink-0 max-sm:-order-1 sm:-ml-2">{closeButtonElement}</div>
            ) : null}
          </div>
        ) : !inline ? (
          <div
            className={`pointer-events-none absolute right-4 top-4 z-10 sm:right-5 sm:top-5 ${floatingCloseClassName}`}
          >
            <div className="pointer-events-auto">{closeButtonElement}</div>
          </div>
        ) : null}

        {children}

        {footerActions && (
          <div className="flex-shrink-0 border-t border-[var(--glass-border-subtle)] glass-header px-4 pt-3 pb-[calc(0.75rem+env(safe-area-inset-bottom,0px))] sm:px-6 sm:pt-4 sm:pb-[calc(1rem+env(safe-area-inset-bottom,0px))]">
            {footerActions}
          </div>
        )}
      </div>
    </div>
  );
}
