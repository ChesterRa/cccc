import { supportsAcpMode } from "../../types";
import { useEffect } from "react";
import { Trans, useTranslation } from "react-i18next";
import { RefreshCw } from "lucide-react";
import { useGroupStore } from "../../stores";
import { RUNTIME_INFO, SUPPORTED_RUNTIMES, type RuntimeMode } from "../../types";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { runtimePreviewKeys } from "../../utils/runtimePreview";
import { SelectCombobox } from "../SelectCombobox";
import { Button } from "../ui/button";
import { LcdSpinner } from "../LcdSpinner";
import { LcdIcon } from "../Icons";

export function RuntimeSelector({
  value,
  onChange,
  runtimeMode = "default",
  disabled = false,
  allowUndetected = false,
  ariaLabel,
  className,
  allowedRuntimes,
  showHint = true,
  quietWhenDetected = false,
}: {
  value: string;
  onChange: (value: string) => void;
  runtimeMode?: RuntimeMode;
  disabled?: boolean;
  allowUndetected?: boolean;
  ariaLabel?: string;
  className?: string;
  allowedRuntimes?: readonly string[];
  showHint?: boolean;
  /** Drop the status line when there is nothing to act on; problems and checks in progress stay. */
  quietWhenDetected?: boolean;
}) {
  const { t } = useTranslation("actors");
  const runtimes = useGroupStore((s) => s.runtimes);
  const status = useGroupStore((s) => s.runtimeDetectionStatus);
  const refresh = useGroupStore((s) => s.refreshRuntimes);
  useEffect(() => {
    if (status === "idle") void refresh();
  }, [status, refresh]);
  const selectedInfo = runtimes.find((item) => item.name === value);
  const selectedKey = runtimeDetectionKey(value, selectedInfo, status, runtimeMode);
  const captionKey =
    status === "error"
      ? "failed"
      : value === "deepseek" && selectedKey === "detected" && !selectedInfo?.path
        ? "deepseekSetup"
        : selectedKey;
  const checking = status === "idle" || status === "loading";
  // A Web Model or custom runtime has no local CLI to find, so there is nothing to recheck.
  const showDetection = !quietWhenDetected || !["web", "custom"].includes(captionKey);
  const showStatus = !quietWhenDetected || captionKey !== "detected";
  const preview = runtimePreviewKeys(value);
  const modeLabel = supportsAcpMode(value)
    ? runtimeMode === "acp"
      ? "ACP"
      : "TUI"
    : value === "pi"
      ? "RPC"
      : "";

  return (
    <div className="space-y-1">
      <SelectCombobox
        className={
          className ||
          "w-full min-h-[44px] rounded-xl border px-4 py-2.5 text-sm glass-input text-[var(--color-text-primary)]"
        }
        contentClassName="[&_[role=option]_.truncate]:whitespace-normal"
        value={value}
        onChange={onChange}
        disabled={disabled}
        ariaLabel={ariaLabel || t("runtime")}
        items={SUPPORTED_RUNTIMES.filter(
          (runtime) => !allowedRuntimes || allowedRuntimes.includes(runtime),
        )
          .map((runtime) => {
            const runtimePreview = runtimePreviewKeys(runtime);
            const info = runtimes.find((item) => item.name === runtime);
            const key = runtimeDetectionKey(runtime, info, status);
            const showBothModes = runtime === "antigravity" || Boolean(runtimePreview);
            const acp = showBothModes ? runtimeDetectionKey(runtime, info, status, "acp") : null;
            const missing = key === "missing" && (acp === null || acp === "missing");
            const description =
              acp !== null
                ? `TUI: ${t(`runtimeDetection.${key}`)} · ACP: ${t(`runtimeDetection.${acp}`)}`
                : key === "failed" || key === "unknown"
                  ? t(`runtimeDetection.${key}`)
                  : undefined;
            return {
              value: runtime,
              label: runtimePreview
                ? t(runtimePreview.label)
                : runtime === "pi"
                  ? `${RUNTIME_INFO[runtime].label} (RPC)`
                  : RUNTIME_INFO[runtime]?.label || runtime,
              description,
              group: missing ? t("runtimeSwitch.notDetected") : undefined,
              disabled: !allowUndetected && runtime !== "antigravity" && missing,
            };
          })
          .sort((left, right) => Number(Boolean(left.group)) - Number(Boolean(right.group)))}
        searchable
      />
      {showDetection ? (
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 text-xs">
          {showStatus ? (
            <span
              role="status"
              data-status-tone={
                captionKey === "failed" || captionKey === "missing" ? "warning" : undefined
              }
              className={
                captionKey === "failed" || captionKey === "missing"
                  ? "text-orange-700 dark:text-orange-300"
                  : "text-[var(--color-text-muted)]"
              }
            >
              {modeLabel ? `${modeLabel}: ` : ""}
              {captionKey === "deepseekSetup" ? (
                <Trans
                  ns="actors"
                  i18nKey="runtimeDetection.deepseekSetup"
                  components={[<code key="command" className="whitespace-nowrap" />]}
                />
              ) : (
                t(`runtimeDetection.${captionKey}`)
              )}
            </span>
          ) : null}
          <Button
            type="button"
            variant="ghost"
            data-lcd-key
            size="sm"
            className="ml-auto min-h-[44px] gap-1.5 text-xs"
            disabled={disabled || checking}
            onClick={() => void refresh()}
          >
            {checking ? (
              <LcdSpinner className="h-[13px] w-[13px]">
                <LcdIcon icon={RefreshCw} glyph="reload" size={13} aria-hidden="true" />
              </LcdSpinner>
            ) : (
              <LcdIcon icon={RefreshCw} glyph="reload" size={13} aria-hidden="true" />
            )}
            {t("runtimeDetection.recheck")}
          </Button>
        </div>
      ) : null}
      {showHint || value === "pi" || preview ? (
        <p className="text-[11px] leading-4 text-[var(--color-text-muted)]">
          {showHint ? t("runtimeDetection.scope") : null}
          {value === "pi" ? ` ${t("piRuntimeHint")}` : ""}
          {preview ? ` ${t(preview.hint)}` : ""}
        </p>
      ) : null}
    </div>
  );
}
