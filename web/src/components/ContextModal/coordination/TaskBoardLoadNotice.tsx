import { classNames } from "../../../utils/classNames";
import { SettingsNotice } from "../../modals/settings/SettingsKit";
import type { ContextTranslator } from "../model";
import type { ContextModalUi } from "../ui";

export function TaskBoardLoadNotice({
  error,
  loading,
  tr,
  ui,
  onRetry,
}: {
  error: string;
  loading: boolean;
  tr: ContextTranslator;
  ui: ContextModalUi;
  onRetry: () => void;
}) {
  if (error) {
    return (
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2" role="alert">
        <SettingsNotice tone="error" role={null} className="flex-1 basis-60 break-words">
          {error || tr("context.failedToLoadTasks", "Failed to load tasks")}
        </SettingsNotice>
        <button type="button" className={ui.buttonSecondaryClass} onClick={onRetry}>
          {tr("common:retry", "Retry")}
        </button>
      </div>
    );
  }
  if (!loading) return null;
  return (
    <div className={classNames("text-sm", ui.mutedTextClass)} role="status">
      {tr("context.loadingTasks", "Loading tasks…")}
    </div>
  );
}
