import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { classNames } from "../../utils/classNames";
import { MESSAGE_IMAGE_PREVIEW_HEIGHT_PX } from "./imageLayout";
import { ImagePreviewFailure } from "./ImagePreviewFailure";
import { resolveSvgImageSource } from "./svgImageSource";
import {
  openAttachmentResource,
  type MessageAttachmentSource,
} from "../resourcePanel/openAttachmentResource";

const IMAGE_LOAD_ERROR_CACHE = new Set<string>();
// The transparency grid is drawn in the panel tones, and the picture shows as it is:
// no shadow and no contrast lift.
const IMAGE_CANVAS_STYLE = {
  backgroundColor: "var(--lcd-panel)",
  backgroundImage:
    "linear-gradient(45deg, var(--lcd-panel-2) 25%, transparent 25%, transparent 75%, var(--lcd-panel-2) 75%), linear-gradient(45deg, var(--lcd-panel-2) 25%, transparent 25%, transparent 75%, var(--lcd-panel-2) 75%)",
  backgroundPosition: "0 0, 8px 8px",
  backgroundSize: "16px 16px",
} as const;

export function ImagePreview({
  resource,
  href,
  downloadHref,
  downloadName,
  alt,
  isSvg,
  isUserMessage,
  isDark,
  layout = "hero",
}: {
  resource: MessageAttachmentSource;
  href: string;
  downloadHref: string;
  downloadName: string;
  alt: string;
  isSvg: boolean;
  isUserMessage: boolean;
  isDark: boolean;
  /** thumb: a 48 px square for compact lists, loaded only when it scrolls into view. */
  layout?: "hero" | "grid" | "thumb";
}) {
  const [loadError, setLoadError] = useState(() => IMAGE_LOAD_ERROR_CACHE.has(href));
  const [resolvedHref, setResolvedHref] = useState<string>(isSvg ? "" : href);
  const [isResolvingSvg, setIsResolvingSvg] = useState<boolean>(isSvg);
  const [displaySrc, setDisplaySrc] = useState<string>(isSvg ? "" : href);
  const { t } = useTranslation("chat");
  const isGridLayout = layout === "grid";
  const isThumb = layout === "thumb";
  const previewHeight = MESSAGE_IMAGE_PREVIEW_HEIGHT_PX[layout];

  useEffect(() => {
    let cancelled = false;
    let objectUrl = "";

    setLoadError(false);
    if (!isSvg || href.startsWith("blob:") || href.startsWith("data:")) {
      setResolvedHref(href);
      setIsResolvingSvg(false);
      return undefined;
    }

    setIsResolvingSvg(true);

    void (async () => {
      try {
        const resp = await fetch(href, { credentials: "same-origin" });
        if (!resp.ok) {
          throw new Error(`svg_fetch_failed:${resp.status}`);
        }
        const blob = await resp.blob();
        const resolved = await resolveSvgImageSource(blob);
        // The source may have changed while the response body was loading.
        if (cancelled) return;
        if (resolved.kind === "raster") {
          objectUrl = URL.createObjectURL(resolved.blob);
          setResolvedHref(objectUrl);
        } else {
          setResolvedHref(resolved.src);
        }
        setIsResolvingSvg(false);
      } catch {
        if (!cancelled) {
          setLoadError(true);
          setIsResolvingSvg(false);
        }
      }
    })();

    return () => {
      cancelled = true;
      if (objectUrl) {
        URL.revokeObjectURL(objectUrl);
      }
    };
  }, [href, isSvg]);

  useEffect(() => {
    const nextSrc = resolvedHref || href;
    if (!nextSrc) {
      setDisplaySrc("");
      return undefined;
    }
    if (nextSrc === displaySrc) {
      return undefined;
    }
    if (!displaySrc || nextSrc.startsWith("blob:") || nextSrc.startsWith("data:")) {
      setDisplaySrc(nextSrc);
      return undefined;
    }

    let cancelled = false;
    const img = new Image();
    const finalize = () => {
      if (cancelled) return;
      setDisplaySrc(nextSrc);
    };
    const fail = () => {
      if (cancelled) return;
      IMAGE_LOAD_ERROR_CACHE.add(href);
      setLoadError(true);
    };

    img.onload = finalize;
    img.onerror = fail;
    img.src = nextSrc;
    if (typeof img.decode === "function") {
      void img
        .decode()
        .then(finalize)
        .catch(() => {
          void 0;
        });
    }

    return () => {
      cancelled = true;
      img.onload = null;
      img.onerror = null;
    };
  }, [displaySrc, href, resolvedHref]);

  if (loadError) {
    return (
      <ImagePreviewFailure
        href={downloadHref}
        downloadName={downloadName}
        alt={alt}
        isUserMessage={isUserMessage}
        isDark={isDark}
        layout={layout}
        height={previewHeight}
        title={t("download", { name: alt })}
        unavailableLabel={t("imagePreviewUnavailable", {
          defaultValue: "Image preview unavailable",
        })}
        openOriginalLabel={t("downloadOriginalImage", { defaultValue: "Open the original image" })}
      />
    );
  }

  return (
    <button
      type="button"
      className={classNames(
        "group inline-flex overflow-hidden border transition-colors",
        isThumb ? "w-12 shrink-0 rounded-md p-0.5" : "w-full rounded-xl",
        isThumb ? null : isGridLayout ? "p-1.5" : "p-2",
        isUserMessage
          ? "border-[rgb(35,36,37)]/14 bg-white/10 hover:bg-white/14"
          : isDark
            ? "border-white/10 bg-slate-900/45 hover:bg-slate-900/55"
            : "border-[rgba(15,23,42,0.12)] bg-[rgb(238,241,245)] hover:bg-[rgb(232,236,241)]",
      )}
      onClick={() => openAttachmentResource(resource, "image", alt, isSvg)}
      data-image-frame
      aria-label={t("openImagePreview", { name: alt })}
      title={t("openImagePreview", { name: alt })}
      disabled={isResolvingSvg}
      style={{ height: previewHeight }}
    >
      {isResolvingSvg ? (
        <div
          className={classNames(
            "flex h-full w-full items-center justify-center rounded-lg border px-4 text-xs",
            isUserMessage
              ? "border-[rgb(35,36,37)]/40 bg-[rgb(35,36,37)]/16 text-white"
              : "border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]",
          )}
          data-image-canvas
        >
          {alt}
        </div>
      ) : (
        <img
          src={displaySrc || resolvedHref || href}
          alt={alt}
          data-image-canvas
          className={classNames(
            "block h-full w-full cursor-zoom-in transition-opacity group-hover:opacity-95",
            isThumb ? "rounded object-cover" : "rounded-lg object-contain",
            isSvg
              ? null
              : isUserMessage
                ? "bg-white"
                : isDark
                  ? "bg-slate-950/80"
                  : "bg-white shadow-[0_10px_24px_-18px_rgba(15,23,42,0.22),0_0_0_1px_rgba(15,23,42,0.08)]",
          )}
          style={isSvg ? undefined : IMAGE_CANVAS_STYLE}
          loading={isSvg || isThumb ? "lazy" : "eager"}
          decoding="async"
          onError={(event) => {
            // A previous preview can remain visible while the next source is preloaded.
            if (event.currentTarget.getAttribute("src") !== (resolvedHref || href)) return;
            IMAGE_LOAD_ERROR_CACHE.add(href);
            setLoadError(true);
          }}
        />
      )}
    </button>
  );
}
