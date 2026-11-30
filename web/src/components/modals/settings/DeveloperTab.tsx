// DeveloperTab configures developer mode and its diagnostics.
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { LogComponent } from "../../../services/api/diagnostics";
import { copyTextToClipboard } from "../../../utils/copy";
import { buildMismatch, type RuntimeBuildInfo } from "../../../utils/runtimeBuildInfo";
import type { RuntimeVisibilityMode } from "../../../utils/runtimeVisibility";
import { SegmentedChoice } from "../../ui/segmented-choice";
import { dangerButtonClass, secondaryButtonClass } from "./types";
import {
  SettingsCard,
  SettingsNotice,
  SettingsNumberInput,
  SettingsPage,
  SettingsRow,
  SettingsSaveBar,
  SettingsSwitch,
} from "./SettingsKit";

interface DeveloperTabProps {
  isDark: boolean;
  groupId?: string;
  runtimeVersion: string;
  runtimeBuildInfo?: RuntimeBuildInfo;
  daemonVersion: string;
  runtimeInfoErr: string;
  developerMode: boolean;
  savedDeveloperMode: boolean;
  setDeveloperMode: (v: boolean) => void;
  terminalBacklogMiB: number;
  setTerminalBacklogMiB: (v: number) => void;
  terminalScrollbackLines: number;
  setTerminalScrollbackLines: (v: number) => void;
  peerRuntimeVisibility: RuntimeVisibilityMode;
  setPeerRuntimeVisibility: (v: RuntimeVisibilityMode) => void;
  assistantRuntimeVisibility: RuntimeVisibilityMode;
  setAssistantRuntimeVisibility: (v: RuntimeVisibilityMode) => void;
  obsBusy: boolean;
  /** The fields differ from the saved values, or those are not known yet. */
  observabilityDirty: boolean;
  onSaveObservability: () => void;
  // Debug snapshot
  debugSnapshot: string;
  debugSnapshotErr: string;
  debugSnapshotBusy: boolean;
  onLoadDebugSnapshot: () => void;
  onClearDebugSnapshot: () => void;
  // Log tail
  logComponent: LogComponent;
  setLogComponent: (v: LogComponent) => void;
  logLines: number;
  setLogLines: (v: number) => void;
  logText: string;
  logErr: string;
  logBusy: boolean;
  onLoadLogTail: () => void;
  onClearLogs: () => void;
  // Registry maintenance
  registryBusy: boolean;
  registryErr: string;
  registryResult: {
    dry_run: boolean;
    scanned_groups: number;
    missing_group_ids: string[];
    corrupt_group_ids: string[];
    removed_group_ids: string[];
    removed_default_scope_keys: string[];
  } | null;
  onPreviewRegistry: () => void;
  onReconcileRegistry: () => void;
}

export function DeveloperTab({
  groupId,
  runtimeVersion,
  runtimeBuildInfo,
  daemonVersion,
  runtimeInfoErr,
  developerMode,
  savedDeveloperMode,
  setDeveloperMode,
  terminalBacklogMiB,
  setTerminalBacklogMiB,
  terminalScrollbackLines,
  setTerminalScrollbackLines,
  peerRuntimeVisibility,
  setPeerRuntimeVisibility,
  assistantRuntimeVisibility,
  setAssistantRuntimeVisibility,
  obsBusy,
  observabilityDirty,
  onSaveObservability,
  debugSnapshot,
  debugSnapshotErr,
  debugSnapshotBusy,
  onLoadDebugSnapshot,
  onClearDebugSnapshot,
  logComponent,
  setLogComponent,
  logLines,
  setLogLines,
  logText,
  logErr,
  logBusy,
  onLoadLogTail,
  onClearLogs,
  registryBusy,
  registryErr,
  registryResult,
  onPreviewRegistry,
  onReconcileRegistry,
}: DeveloperTabProps) {
  const { t } = useTranslation("settings");
  const [copyStatus, setCopyStatus] = useState<"" | "copied" | "copyFailed">("");
  const missing = Array.isArray(registryResult?.missing_group_ids)
    ? registryResult!.missing_group_ids
    : [];
  const corrupt = Array.isArray(registryResult?.corrupt_group_ids)
    ? registryResult!.corrupt_group_ids
    : [];
  const removed = Array.isArray(registryResult?.removed_group_ids)
    ? registryResult!.removed_group_ids
    : [];
  const versionMismatch = Boolean(
    (runtimeVersion && daemonVersion && runtimeVersion !== daemonVersion) ||
    buildMismatch(runtimeBuildInfo),
  );

  const ids = {
    developerMode: useId(),
    peerRuntime: useId(),
    assistantRuntime: useId(),
    ptyBacklog: useId(),
    webScrollback: useId(),
    logComponent: useId(),
    logLines: useId(),
  };
  const ghost = secondaryButtonClass("sm");
  const visibilityOptions = (["visible", "hidden"] as const).map((value) => ({
    value,
    label: t(`developer.${value}`),
  }));
  const output = (text: string, extraClass = "") => (
    <pre
      className={`m-0 min-h-[100px] overflow-auto rounded-[10px] bg-zinc-900 p-3.5 font-mono text-xs leading-6 whitespace-pre text-zinc-200 ${extraClass}`}
      data-settings-code
    >
      <code>{text || "—"}</code>
    </pre>
  );
  const note = (text: string, tone: "muted" | "error" | "warn" = "muted") => (
    <div
      data-status-tone={tone === "error" ? "error" : tone === "warn" ? "warning" : "muted"}
      className={
        tone === "error"
          ? "text-xs text-rose-600 dark:text-rose-400"
          : tone === "warn"
            ? "text-xs text-amber-700 dark:text-amber-300"
            : "text-xs text-[var(--color-text-muted)]"
      }
    >
      {text}
    </div>
  );

  const warningTitle = t("developer.warningTitle");

  return (
    <SettingsPage
      title={t("developer.title")}
      description={t("developer.description")}
      footer={
        <SettingsSaveBar
          label={t("developer.saveDeveloperSettings")}
          busy={obsBusy}
          disabled={!observabilityDirty}
          onSave={onSaveObservability}
        />
      }
    >
      <SettingsNotice tone="warning">
        <strong className="font-medium">{warningTitle}</strong>
        {warningTitle.endsWith("：") ? "" : " "}
        {t("developer.warningText")}
      </SettingsNotice>
      <SettingsCard
        title={t("developer.runtimeInfoTitle")}
        description={t("developer.runtimeInfoHint")}
        actions={
          versionMismatch || runtimeBuildInfo ? (
            <>
              {versionMismatch ? (
                <span
                  className="inline-flex items-center rounded-full border border-amber-500/30 bg-amber-500/15 px-2.5 text-xs font-medium text-amber-700 dark:text-amber-300"
                  data-status-tone="warning"
                >
                  {t("developer.versionMismatchBadge")}
                </span>
              ) : null}
              {runtimeBuildInfo ? (
                <button
                  type="button"
                  className={ghost}
                  onClick={async () => {
                    const ok = await copyTextToClipboard(
                      JSON.stringify(
                        {
                          web_version: runtimeVersion,
                          daemon_version: daemonVersion,
                          ...runtimeBuildInfo,
                        },
                        null,
                        2,
                      ),
                    );
                    setCopyStatus(ok ? "copied" : "copyFailed");
                  }}
                >
                  {t("developer.copyBuildInfo")}
                </button>
              ) : null}
            </>
          ) : undefined
        }
      >
        <SettingsRow
          label={`${t("developer.ccccVersion")} / ${t("developer.daemonVersion")}`}
          help={versionMismatch ? t("developer.buildMismatchHint") : undefined}
        >
          <span className="inline-flex items-center font-mono text-[13px] text-[var(--color-text-secondary)]">
            {runtimeVersion || "—"} / {daemonVersion || "—"}
          </span>
          <span role="status" className="text-xs text-[var(--color-text-secondary)]">
            {copyStatus ? t(`developer.${copyStatus}`) : ""}
          </span>
        </SettingsRow>
        {runtimeBuildInfo
          ? (["webSource", "daemonSource", "webAssets", "servedEntry", "loadedEntry"] as const).map(
              (key) => (
                <SettingsRow key={key} label={t(`developer.${key}`)}>
                  <span
                    className="min-w-0 max-w-full truncate font-mono text-xs text-[var(--color-text-secondary)]"
                    title={runtimeBuildInfo[key]}
                  >
                    {runtimeBuildInfo[key] || "—"}
                  </span>
                </SettingsRow>
              ),
            )
          : null}
        {runtimeInfoErr ? <div className="py-3">{note(runtimeInfoErr, "error")}</div> : null}
      </SettingsCard>

      <SettingsCard>
        <SettingsRow
          label={t("developer.enableDeveloperMode")}
          help={t("developer.enableHint")}
          labelId={ids.developerMode}
        >
          <SettingsSwitch
            checked={developerMode}
            onChange={setDeveloperMode}
            labelledBy={ids.developerMode}
          />
        </SettingsRow>
      </SettingsCard>

      <SettingsCard
        title={t("developer.runtimeVisibilityTitle")}
        description={t("developer.runtimeVisibilityHint")}
      >
        <SettingsRow
          label={t("developer.peerRuntime")}
          help={t("developer.peerRuntimeHint")}
          labelId={ids.peerRuntime}
        >
          <SegmentedChoice
            kind="value"
            fill={false}
            labelledBy={ids.peerRuntime}
            value={peerRuntimeVisibility}
            options={visibilityOptions}
            onChange={setPeerRuntimeVisibility}
          />
        </SettingsRow>
        <SettingsRow
          label={t("developer.assistantRuntime")}
          help={t("developer.assistantRuntimeHint")}
          labelId={ids.assistantRuntime}
        >
          <SegmentedChoice
            kind="value"
            fill={false}
            labelledBy={ids.assistantRuntime}
            value={assistantRuntimeVisibility}
            options={visibilityOptions}
            onChange={setAssistantRuntimeVisibility}
          />
        </SettingsRow>
      </SettingsCard>

      <SettingsCard
        title={t("developer.terminalBuffers")}
        description={t("developer.terminalBuffersHint")}
      >
        <SettingsRow
          label={t("developer.ptyBacklog")}
          help={t("developer.ptyBacklogHint")}
          htmlFor={ids.ptyBacklog}
        >
          <SettingsNumberInput
            id={ids.ptyBacklog}
            value={terminalBacklogMiB}
            min={1}
            max={50}
            onChange={(value) => setTerminalBacklogMiB(value || 10)}
          />
        </SettingsRow>
        <SettingsRow
          label={t("developer.webScrollback")}
          help={t("developer.webScrollbackHint")}
          htmlFor={ids.webScrollback}
        >
          <SettingsNumberInput
            id={ids.webScrollback}
            value={terminalScrollbackLines}
            min={1000}
            max={200000}
            onChange={(value) => setTerminalScrollbackLines(value || 8000)}
          />
        </SettingsRow>
      </SettingsCard>

      <SettingsCard
        title={t("developer.debugSnapshot")}
        description={t("developer.debugSnapshotHint")}
        actions={
          <>
            <button
              type="button"
              onClick={onLoadDebugSnapshot}
              disabled={!savedDeveloperMode || !groupId || debugSnapshotBusy}
              className={ghost}
            >
              {debugSnapshotBusy ? t("common:loading") : t("developer.refresh")}
            </button>
            <button
              type="button"
              onClick={onClearDebugSnapshot}
              disabled={debugSnapshotBusy}
              className={ghost}
            >
              {t("developer.clear")}
            </button>
          </>
        }
      >
        <div className="flex min-w-0 flex-col gap-2 py-4">
          {!groupId ? note(t("developer.openFromGroup")) : null}
          {debugSnapshotErr ? note(debugSnapshotErr, "error") : null}
          {output(debugSnapshot)}
        </div>
      </SettingsCard>

      <SettingsCard
        title={t("developer.logTail")}
        description={t("developer.logTailHint")}
        actions={
          <button
            type="button"
            onClick={onLoadLogTail}
            disabled={!savedDeveloperMode || logBusy}
            className={ghost}
          >
            {logBusy ? t("common:loading") : t("developer.refresh")}
          </button>
        }
      >
        <SettingsRow label={t("developer.component")} labelId={ids.logComponent}>
          <SegmentedChoice
            kind="value"
            fill={false}
            labelledBy={ids.logComponent}
            value={logComponent}
            options={[
              { value: "daemon", label: "daemon" },
              { value: "daemon_diagnostics", label: t("developer.daemonDiagnostics") },
              { value: "web", label: "web" },
              { value: "im", label: "im" },
            ]}
            onChange={setLogComponent}
          />
        </SettingsRow>
        <SettingsRow label={t("developer.lines")} htmlFor={ids.logLines}>
          <SettingsNumberInput
            id={ids.logLines}
            value={logLines}
            min={50}
            max={2000}
            onChange={(value) => setLogLines(value || 200)}
          />
        </SettingsRow>
        <div className="flex min-w-0 flex-col gap-2 py-4">
          {logComponent === "im" && !groupId ? note(t("developer.imLogsRequireGroup")) : null}
          {logErr ? note(logErr, "error") : null}
          {output(logText, "max-h-[260px]")}
        </div>
      </SettingsCard>

      <SettingsCard
        tone="danger"
        title={t("developer.clearTruncateTitle")}
        actions={
          <button
            type="button"
            onClick={onClearLogs}
            disabled={!savedDeveloperMode || logBusy}
            className={dangerButtonClass("sm")}
          >
            {t("developer.clearTruncate")}
          </button>
        }
      />

      <SettingsCard
        tone="danger"
        title={t("developer.registryTitle")}
        description={t("developer.registryDescription")}
        actions={
          <>
            <button
              type="button"
              onClick={onPreviewRegistry}
              disabled={registryBusy}
              className={ghost}
            >
              {registryBusy ? t("developer.scanning") : t("developer.scan")}
            </button>
            <button
              type="button"
              onClick={onReconcileRegistry}
              disabled={registryBusy || missing.length === 0}
              className={dangerButtonClass("sm")}
            >
              {registryBusy ? t("developer.cleaning") : t("developer.cleanMissing")}
            </button>
          </>
        }
      >
        {registryErr || registryResult ? (
          <div className="flex flex-col gap-2 px-5 py-4 text-xs text-[var(--color-text-secondary)]">
            {registryErr ? note(registryErr, "error") : null}
            {registryResult ? (
              <>
                <div>
                  {t("developer.scanned")}={registryResult.scanned_groups} ·{" "}
                  {t("developer.missing")}={missing.length} · {t("developer.corrupt")}=
                  {corrupt.length}
                  {removed.length > 0 ? ` · ${t("developer.removed")}=${removed.length}` : ""}
                </div>
                {missing.length > 0 ? (
                  <div className="break-all">
                    <span className="text-amber-600 dark:text-amber-400" data-status-tone="warning">
                      {t("developer.missing")}:
                    </span>{" "}
                    {missing.join(", ")}
                  </div>
                ) : null}
                {corrupt.length > 0 ? (
                  <div className="break-all">
                    <span className="text-rose-600 dark:text-rose-400" data-status-tone="error">
                      {t("developer.corrupt")}:
                    </span>{" "}
                    {corrupt.join(", ")}
                  </div>
                ) : null}
                {removed.length > 0 ? (
                  <div className="break-all">
                    <span className="text-emerald-600 dark:text-emerald-400" data-status-tone="ok">
                      {t("developer.removed")}:
                    </span>{" "}
                    {removed.join(", ")}
                  </div>
                ) : null}
              </>
            ) : null}
          </div>
        ) : null}
      </SettingsCard>
    </SettingsPage>
  );
}
