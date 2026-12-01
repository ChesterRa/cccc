import { supportsAcpMode } from "../../types";
import { useEffect } from "react";
import { Trans, useTranslation } from "react-i18next";
import { RefreshCw } from "lucide-react";
import { useGroupStore } from "../../stores";
import type { RuntimeMode } from "../../types";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { runtimeSetupHintKey } from "../../utils/runtimeModes";
import { runtimeSelectorItems } from "./runtimeSelectorModel";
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
    status === "error" && selectedKey !== "retired"
      ? "failed"
      : value === "deepseek" && selectedKey === "detected" && !selectedInfo?.path
        ? "deepseekSetup"
        : selectedKey;
  const warning = ["failed", "missing", "retired"].includes(captionKey);
  const checking = status === "idle" || status === "loading";
  // A Web Model or custom runtime has no local CLI to find, so there is nothing to recheck.
  const showDetection = !quietWhenDetected || !["web", "custom"].includes(captionKey);
  const showStatus = !quietWhenDetected || captionKey !== "detected";
  const setupHintKey = runtimeSetupHintKey(value);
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
          "w-full min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 rounded-xl border px-4 py-2.5 text-sm glass-input text-[var(--color-text-primary)]"
        }
        contentClassName="[&_[role=option]_.truncate]:whitespace-normal"
        value={value}
        onChange={onChange}
        disabled={disabled}
        ariaLabel={ariaLabel || t("runtime")}
        items={runtimeSelectorItems({
          value,
          runtimes,
          status,
          allowedRuntimes,
          allowUndetected,
          notDetectedGroup: t("runtimeSwitch.notDetected"),
          detectionLabel: (key) => t(`runtimeDetection.${key}`),
        })}
        searchable
      />
      {showDetection ? (
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 text-xs">
          {showStatus ? (
            <span
              role="status"
              data-status-tone={warning ? "warning" : undefined}
              className={
                warning ? "text-orange-700 dark:text-orange-300" : "text-[var(--color-text-muted)]"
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
          {captionKey === "retired" ? null : (
            <Button
              type="button"
              variant="ghost"
              data-lcd-key
              size="sm"
              className="ml-auto gap-1.5 text-xs"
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
          )}
        </div>
      ) : null}
      {showHint || value === "pi" || setupHintKey ? (
        <p className="text-[11px] leading-4 text-[var(--color-text-muted)]">
          {showHint ? t("runtimeDetection.scope") : null}
          {value === "pi" ? ` ${t("piRuntimeHint")}` : ""}
          {setupHintKey ? ` ${t(setupHintKey)}` : ""}
        </p>
      ) : null}
    </div>
  );
}
