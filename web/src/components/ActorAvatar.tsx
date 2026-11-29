import { memo, useMemo, useState } from "react";
import type { ActorAvatarBadge } from "../types";
import { classNames } from "../utils/classNames";
import { isWideTwoCharBadge, normalizeAvatarBadge } from "../utils/actorAvatarBadge";
import { withAuthToken } from "../services/api/base";
import { getRuntimeLogoSrc } from "../utils/runtimeLogos";
import { ClaudeLogo } from "./runtimeLogos/ClaudeLogo";

export type ActorAvatarProps = {
  avatarUrl?: string | null;
  avatarBadge?: ActorAvatarBadge | null;
  previewUrl?: string | null;
  runtime?: string | null;
  title?: string | null;
  isUser?: boolean;
  isDark: boolean;
  accentRingClassName?: string | null;
  sizeClassName?: string;
  textClassName?: string;
  className?: string;
};

export const ActorAvatar = memo(function ActorAvatar({
  avatarUrl,
  avatarBadge,
  previewUrl,
  runtime,
  title,
  isUser = false,
  isDark,
  accentRingClassName,
  sizeClassName = "h-8 w-8",
  textClassName = "text-xs",
  className,
}: ActorAvatarProps) {
  const previewSrc = useMemo(() => {
    if (isUser) return null;
    const raw = String(previewUrl || "").trim();
    return raw || null;
  }, [previewUrl, isUser]);

  const customAvatarSrc = useMemo(() => {
    if (isUser) return null;
    const raw = String(avatarUrl || "").trim();
    if (!raw) return null;
    return raw.includes("token=") ? raw : withAuthToken(raw);
  }, [avatarUrl, isUser]);
  const [failedCustomAvatarSrc, setFailedCustomAvatarSrc] = useState<string | null>(null);
  const customAvatarFailed = !!customAvatarSrc && failedCustomAvatarSrc === customAvatarSrc;

  const resolvedBadge = useMemo(
    () => (isUser ? null : normalizeAvatarBadge(avatarBadge)),
    [avatarBadge, isUser],
  );
  const showCustomImage = Boolean(!previewSrc && customAvatarSrc && !customAvatarFailed);
  const showBadge = Boolean(!previewSrc && !showCustomImage && resolvedBadge);
  const badgeTwoChars =
    showBadge && resolvedBadge ? Array.from(resolvedBadge.text).length >= 2 : false;
  const badgeWideTwoChars =
    showBadge && resolvedBadge ? isWideTwoCharBadge(resolvedBadge.text) : false;

  const usesInlineClaudeLogo =
    !isUser &&
    String(runtime || "")
      .trim()
      .toLowerCase() === "claude";
  const runtimeKey = String(runtime || "")
    .trim()
    .toLowerCase();
  const logoClassName =
    runtimeKey === "grok"
      ? "h-[68%] w-[68%] object-contain"
      : runtimeKey === "grok_web_model"
        ? "h-[80%] w-[80%] object-contain"
        : runtimeKey === "cline"
          ? "h-[72%] w-[72%] object-contain"
          : runtimeKey === "copilot"
            ? "h-[88%] w-[88%] object-contain"
            : runtimeKey === "opencode"
              ? "h-[77%] w-[77%] object-contain"
              : "h-full w-full object-contain";

  const logoSrc = useMemo(() => {
    if (isUser || usesInlineClaudeLogo) return null;
    return getRuntimeLogoSrc(runtime);
  }, [isUser, runtime, usesInlineClaudeLogo]);

  const fallbackText = isUser ? "U" : (String(title || "").trim() || "?")[0].toUpperCase();

  return (
    <div
      data-avatar-badge-color={showBadge && resolvedBadge ? resolvedBadge.color : undefined}
      className={classNames(
        "flex flex-shrink-0 items-center justify-center overflow-hidden rounded-full font-bold shadow-sm",
        sizeClassName,
        textClassName,
        isUser
          ? isDark
            ? "bg-[linear-gradient(135deg,#1f2937_0%,#111827_100%)] text-gray-200 border border-white/10"
            : "bg-[linear-gradient(135deg,rgb(245,245,245)_0%,rgb(232,234,236)_100%)] text-[rgb(35,36,37)] border border-black/6"
          : showBadge
            ? "border border-[var(--lcd-rule-strong)]"
            : isDark
              ? "bg-[linear-gradient(135deg,var(--glass-tab-bg-hover)_0%,var(--glass-tab-bg-active)_100%)] text-[var(--color-text-secondary)] border border-[var(--glass-border-subtle)]"
              : "border border-gray-200 bg-white text-gray-700",
        !isUser && accentRingClassName ? `ring-1 ring-inset ${accentRingClassName}` : "",
        className,
      )}
    >
      {previewSrc ? (
        <img src={previewSrc} alt="" className="h-full w-full object-contain" />
      ) : showCustomImage && customAvatarSrc ? (
        <img
          src={customAvatarSrc}
          alt=""
          className="h-full w-full object-contain"
          onError={() => setFailedCustomAvatarSrc(customAvatarSrc)}
        />
      ) : showBadge && resolvedBadge ? (
        <span
          data-avatar-badge=""
          data-avatar-badge-color={resolvedBadge.color}
          className={classNames(
            "flex h-full w-full items-center justify-center font-mono font-semibold leading-none select-none",
            badgeWideTwoChars
              ? "text-[0.76em] tracking-[-0.06em]"
              : badgeTwoChars
                ? "text-[0.88em] tracking-[-0.04em]"
                : "text-[1em]",
          )}
        >
          {resolvedBadge.text}
        </span>
      ) : usesInlineClaudeLogo ? (
        <ClaudeLogo className="h-3/5 w-3/5" />
      ) : logoSrc ? (
        <span className="flex h-full w-full items-center justify-center bg-white" data-runtime-logo>
          <img src={logoSrc} alt="" className={logoClassName} />
        </span>
      ) : (
        fallbackText
      )}
    </div>
  );
});
