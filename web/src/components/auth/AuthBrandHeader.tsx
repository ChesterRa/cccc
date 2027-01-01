import type { ReactNode } from "react";

import { useTheme } from "../../hooks/useTheme";
import { useBrandingStore } from "../../stores";
import { resolveThemeAwareLogoUrl } from "../../utils/branding";

/** The logo and product name that open every sign-in screen. */
export function AuthBrandHeader({ children }: { children?: ReactNode }) {
  const { isDark } = useTheme();
  const branding = useBrandingStore((state) => state.branding);
  return (
    <div className="mb-6 flex flex-col items-center gap-1">
      <div className="mb-2 flex h-12 min-w-[48px] max-w-[220px] items-center justify-center overflow-hidden rounded-2xl border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 shadow-sm">
        <img
          src={resolveThemeAwareLogoUrl(branding.logo_icon_url, isDark)}
          alt={`${branding.product_name} logo`}
          className="max-h-7 w-auto max-w-full object-contain"
        />
      </div>
      <h1 className="gradient-text text-lg font-semibold">{branding.product_name}</h1>
      {children}
    </div>
  );
}
