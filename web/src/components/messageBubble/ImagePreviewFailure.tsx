import { classNames } from "../../utils/classNames";
import { ImageIcon } from "../Icons";
import { AuthenticatedDownloadLink } from "../AuthenticatedDownloadLink";

export function ImagePreviewFailure({
  href,
  downloadName,
  alt,
  isUserMessage,
  isDark,
  layout,
  height,
  title,
  unavailableLabel,
  openOriginalLabel,
}: {
  href: string;
  downloadName: string;
  alt: string;
  isUserMessage: boolean;
  isDark: boolean;
  layout: "hero" | "grid" | "thumb";
  height: number;
  title: string;
  unavailableLabel: string;
  openOriginalLabel: string;
}) {
  const isGridLayout = layout === "grid";
  if (layout === "thumb") {
    // Too small for the explanation: the square keeps its place, and the title says the rest.
    return (
      <AuthenticatedDownloadLink
        href={href}
        className="flex h-12 w-12 shrink-0 items-center justify-center rounded-md border border-dashed border-[var(--glass-border-subtle)] text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg)]"
        title={`${unavailableLabel} · ${title}`}
        download={downloadName}
        data-image-frame
      >
        <ImageIcon size={18} className="opacity-75" />
        <span className="sr-only">{`${unavailableLabel}: ${alt}`}</span>
      </AuthenticatedDownloadLink>
    );
  }

  return (
    <AuthenticatedDownloadLink
      href={href}
      className={classNames(
        "group flex w-full flex-col overflow-hidden rounded-xl border p-2 text-left transition-colors",
        isUserMessage
          ? isDark
            ? "border-[rgb(35,36,37)]/24 bg-white/10 text-white hover:bg-white/14"
            : "border-[rgba(15,23,42,0.18)] bg-white text-[rgb(35,36,37)] shadow-[0_8px_22px_-18px_rgba(15,23,42,0.34)] hover:bg-[rgb(248,250,252)]"
          : isDark
            ? "border-white/10 bg-slate-900/50 text-slate-300 hover:bg-slate-900/65"
            : "border-[rgba(15,23,42,0.12)] bg-[rgb(238,241,245)] text-[var(--color-text-secondary)] hover:bg-[rgb(232,236,241)]",
      )}
      style={{ height }}
      title={title}
      download={downloadName}
      data-image-frame
    >
      <div
        className={classNames(
          "flex min-h-0 w-full flex-1 flex-col items-center justify-center overflow-hidden rounded-lg border border-dashed text-center",
          isGridLayout ? "px-2" : "px-4",
          isUserMessage
            ? isDark
              ? "border-white/20 bg-black/10"
              : "border-[rgba(15,23,42,0.24)] bg-[rgb(241,245,249)]"
            : isDark
              ? "border-white/12 bg-slate-950/70"
              : "border-[rgba(15,23,42,0.14)] bg-white/85",
        )}
        data-image-canvas
      >
        <ImageIcon
          size={isGridLayout ? 20 : 24}
          className={classNames(
            "flex-shrink-0 opacity-75",
            isGridLayout ? "mb-1" : "mb-3",
            isDark ? "text-white" : "text-[rgb(71,85,105)]",
          )}
        />
        <div
          className={classNames(
            "w-full font-semibold",
            isGridLayout ? "line-clamp-2 break-words text-xs leading-4" : "text-xs",
            isDark ? "text-white" : "text-[rgb(30,41,59)]",
          )}
        >
          {unavailableLabel}
        </div>
        <div
          className={classNames(
            "w-full",
            isGridLayout ? "mt-0.5 truncate text-xs leading-4" : "mt-1 text-xs",
            isDark ? "text-white/72" : "text-[rgb(100,116,139)]",
          )}
          data-status-tone="muted"
        >
          {openOriginalLabel}
        </div>
      </div>
      <div className={classNames("min-w-0 px-1", isGridLayout ? "pt-1" : "pt-2")}>
        <div
          className={classNames(
            "truncate text-xs font-medium",
            isDark ? "text-white/88" : "text-[rgb(51,65,85)]",
          )}
        >
          {alt}
        </div>
      </div>
    </AuthenticatedDownloadLink>
  );
}
