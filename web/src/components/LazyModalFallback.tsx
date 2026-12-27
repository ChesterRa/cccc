import { useTranslation } from "react-i18next";
import { LcdSpinner } from "./LcdSpinner";
import { useScrimEntry } from "./ui/useScrimEntry";

/** Stands in for a window while its code loads. */
export function LazyModalFallback() {
  const { t } = useTranslation("common");
  const scrimRef = useScrimEntry<HTMLDivElement>();
  return (
    <div className="fixed inset-0 z-[90] flex items-center justify-center">
      <div ref={scrimRef} className="absolute inset-0 glass-overlay" aria-hidden="true" />
      <div className="relative flex min-w-[120px] items-center justify-center gap-2 px-5 py-4 text-sm font-medium text-[var(--color-text-secondary)] glass-modal">
        <LcdSpinner className="h-4 w-4" />
        <span>{t("loading")}</span>
      </div>
    </div>
  );
}
