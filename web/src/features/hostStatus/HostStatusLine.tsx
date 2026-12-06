import { useTranslation } from "react-i18next";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import { classNames } from "../../utils/classNames";
import { formatBytes, formatLoad, formatPercent } from "./hostStatusReading";
import { HOST_STATUS_STALE_MS, useHostStatus } from "./useHostStatus";
import { useStatusBarPrefs, type StatusBarItem } from "./statusBarPrefs";

const ITEM_LABEL: Record<StatusBarItem, string> = {
  memory: "hostStatusRowMemory",
  cpu: "hostStatusRowCpu",
  disk: "hostStatusRowDisk",
};

/**
 * The CCCC host's readings at the bottom of the sidebar, one per row, with the details one
 * click away. It renders nothing when every item is turned off or the daemon will not give a
 * reading.
 */
export function HostStatusLine({
  enabled,
}: {
  /** Whether to read and show now: a private Web administrator, with the sidebar in view. */
  enabled: boolean;
}) {
  const { t, i18n } = useTranslation("layout");
  const { items } = useStatusBarPrefs();
  const status = useHostStatus(enabled && items.length > 0);
  if (!enabled || !items.length || status.unavailable) return null;

  const locale = i18n.resolvedLanguage ?? i18n.language ?? "en";
  const reading = status.reading;
  // A failed read and a reading left too long without a refresh look the same: not updated.
  const stale =
    status.failed ||
    (status.receivedAt !== null && Date.now() - status.receivedAt > HOST_STATUS_STALE_MS);
  const memory =
    reading?.memoryAvailable != null ? formatBytes(reading.memoryAvailable, locale) : "—";
  const cpu = reading?.cpuBusy != null ? formatPercent(reading.cpuBusy, locale) : "—";
  const disk = reading?.diskAvailable != null ? formatBytes(reading.diskAvailable, locale) : "—";
  const rows = items.map((item) => ({
    item,
    label: t(ITEM_LABEL[item]),
    value: item === "memory" ? memory : item === "cpu" ? cpu : disk,
  }));
  const summary = rows.map((row) => `${row.label} ${row.value}`).join(", ");
  const sampled = reading?.sampledAt ? new Date(reading.sampledAt) : null;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <button
          type="button"
          aria-label={t("hostStatusAria", { summary })}
          data-host-status
          data-stale={stale || undefined}
          className={classNames(
            // A phone's drawer is fixed to the screen, so the last row keeps clear of its home bar.
            "grid w-full shrink-0 grid-cols-[minmax(0,1fr)_auto] gap-x-3 border-t border-[var(--glass-border-subtle)] px-4 pt-1.5 pb-[calc(0.375rem+env(safe-area-inset-bottom,0px))] text-left text-xs leading-5 tabular-nums md:pb-1.5 text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)]",
            stale ? "opacity-60" : "",
          )}
        >
          {rows.map((row) => (
            <span key={row.item} className="contents" data-host-status-item={row.item}>
              <span className="min-w-0 truncate">{row.label}</span>
              <span className="text-right">{row.value}</span>
            </span>
          ))}
        </button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        side="top"
        className="w-[min(18rem,calc(100vw-1rem))] space-y-2 p-3 text-xs leading-5"
        data-host-status-details
      >
        <div className="font-semibold text-[var(--color-text-primary)]">{t("hostStatusTitle")}</div>
        <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 tabular-nums">
          <Row label={t("hostStatusRowMemory")} value={memory} />
          {reading?.memoryTotal != null ? (
            <Row label={t("hostStatusTotal")} value={formatBytes(reading.memoryTotal, locale)} />
          ) : null}
          {reading?.limit ? (
            <>
              <Row label={t("hostStatusLimit")} value={formatBytes(reading.limit.bytes, locale)} />
              {reading.limit.headroomEstimate != null ? (
                <Row
                  label={t("hostStatusLimitHeadroom")}
                  value={formatBytes(reading.limit.headroomEstimate, locale)}
                />
              ) : null}
            </>
          ) : null}
          <Row label={t("hostStatusRowCpu")} value={cpu} />
          {reading?.load1 != null ? (
            <Row label={t("hostStatusLoad")} value={formatLoad(reading.load1, locale)} />
          ) : null}
          {reading?.cpuCount != null ? (
            <Row label={t("hostStatusCores")} value={String(reading.cpuCount)} />
          ) : null}
          {reading?.swapTotal && reading.swapUsed != null ? (
            <Row
              label={t("hostStatusSwap")}
              value={`${formatBytes(reading.swapUsed, locale)} / ${formatBytes(reading.swapTotal, locale)}`}
            />
          ) : null}
          <Row label={t("hostStatusRowDisk")} value={disk} />
          {reading?.diskTotal != null ? (
            <Row label={t("hostStatusDiskTotal")} value={formatBytes(reading.diskTotal, locale)} />
          ) : null}
          {sampled && !Number.isNaN(sampled.getTime()) ? (
            <Row
              label={t("hostStatusSampled")}
              value={sampled.toLocaleTimeString(locale, { hour12: false })}
            />
          ) : null}
        </dl>
        {stale ? (
          <p className="text-[var(--color-text-secondary)]" data-host-status-stale>
            {t("hostStatusStale")}
          </p>
        ) : null}
        {reading?.limit?.scope === "ancestor" ? (
          <p className="text-[var(--color-text-tertiary)]" data-host-status-limit-shared>
            {t("hostStatusLimitShared")}
          </p>
        ) : null}
        {reading?.memoryBasis === "macos_free_inactive" ? (
          <p className="text-[var(--color-text-tertiary)]" data-host-status-estimate>
            {t("hostStatusMacEstimate")}
          </p>
        ) : null}
        <p className="text-[var(--color-text-tertiary)]" data-host-status-disk-scope>
          {t("hostStatusDiskScope")}
        </p>
        {reading?.environment === "wsl" ? (
          <p className="text-[var(--color-text-tertiary)]" data-host-status-wsl>
            {t("hostStatusWsl")}
          </p>
        ) : null}
        <p className="border-t border-[var(--glass-border-subtle)] pt-2 text-[var(--color-text-tertiary)]">
          {t("hostStatusSettingsHint", {
            more: t("moreAppearanceSettings"),
            item: t("statusBarLabel"),
          })}
        </p>
      </PopoverContent>
    </Popover>
  );
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <>
      <dt className="text-[var(--color-text-tertiary)]">{label}</dt>
      <dd className="text-right text-[var(--color-text-primary)]">{value}</dd>
    </>
  );
}
