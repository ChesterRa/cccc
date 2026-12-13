import { useTranslation } from "react-i18next";
import { useModalStore } from "../../stores/useModalStore";
import { Button } from "../ui/button";

export function PendingJumpNotice() {
  const cancel = useModalStore((state) => state.cancelPendingJump);
  const { t } = useTranslation("chat");
  if (!cancel) return null;
  return (
    <div
      className="flex shrink-0 items-center gap-3 border-t border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-4 py-2 text-sm text-[var(--color-text-primary)]"
      role="status"
    >
      <span className="min-w-0 flex-1">{t("notifications.afterEditing")}</span>
      <Button type="button" size="sm" variant="outline" onClick={cancel}>
        {t("notifications.cancelJump")}
      </Button>
    </div>
  );
}
