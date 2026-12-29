import { isRetiredRuntime, isWebModelRuntime } from "../../types";
import { AlertTriangle } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { ActorProfile } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import { skippedApprovalsNote } from "../../utils/commandLimit";
import type { StructuredVoiceRole } from "../../features/voice/voiceRuntimeOptions";
import { SelectCombobox } from "../SelectCombobox";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { Surface } from "../ui/surface";
import {
  formatRuntimeCommand,
  runtimeProfileScopeLabel,
  runtimeProfileRuntimeLabel,
} from "./runtimeProfileControlsModel";
import { LcdIcon } from "../Icons";
import { modeChoiceProps } from "./modeChoice";

export type RuntimeConfigurationMode = "custom" | "profile";

export function OpenCodeManagedModelHint({
  runtime,
  structuredRole,
}: {
  runtime?: string | null;
  structuredRole?: StructuredVoiceRole;
}) {
  const { t } = useTranslation("actors");
  const name = runtime?.trim().toLowerCase();
  if (name !== "opencode" && name !== "kilo") return null;
  const terminalMember = name === "kilo" && !structuredRole;
  return (
    <p
      className="mt-1.5 flex items-start gap-1.5 text-xs font-medium leading-5 text-orange-700 dark:text-orange-300"
      data-status-tone="warning"
    >
      <LcdIcon
        icon={AlertTriangle}
        glyph="warning-diamond"
        size={14}
        className="mt-0.5 shrink-0"
        aria-hidden="true"
      />
      <span className="min-w-0">
        {t(terminalMember ? "kiloManagedModelHint" : "opencodeManagedModelHint")}
      </span>
    </p>
  );
}

export function RuntimeConfigurationModePicker({
  value,
  disabled,
  onChange,
}: {
  value: RuntimeConfigurationMode;
  disabled?: boolean;
  onChange: (value: RuntimeConfigurationMode) => void;
}) {
  const { t } = useTranslation("actors");
  return (
    <div>
      <div className="mb-2 text-xs font-medium text-[var(--color-text-muted)]">
        {t("creationMode")}
      </div>
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
        <Button
          type="button"
          variant="outline"
          {...modeChoiceProps(value === "custom")}
          onClick={() => onChange("custom")}
          disabled={disabled}
        >
          {t("customAgent")}
        </Button>
        <Button
          type="button"
          variant="outline"
          {...modeChoiceProps(value === "profile")}
          onClick={() => onChange("profile")}
          disabled={disabled}
        >
          {t("fromActorProfile")}
        </Button>
      </div>
    </div>
  );
}

export function RuntimeProfilePicker({
  value,
  profiles,
  busy,
  disabled,
  emptyHint,
  hostNote,
  detailsLabel,
  structuredRole,
  onChange,
}: {
  value: string;
  profiles: ActorProfile[];
  busy: boolean;
  disabled?: boolean;
  emptyHint?: string;
  hostNote?: string;
  detailsLabel?: string;
  /** Chet or the Voice Secretary: label each Profile with the mode the role runs it in. */
  structuredRole?: StructuredVoiceRole;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation("actors");
  const selected = profiles.find((profile) => actorProfileIdentityKey(profile) === value);
  const selectedCommand =
    selected && !isWebModelRuntime(selected.runtime) ? formatRuntimeCommand(selected.command) : "";
  return (
    <div className="space-y-3">
      <div>
        <label className="mb-2 block text-xs font-medium text-[var(--color-text-muted)]">
          {t("actorProfile")}
        </label>
        <SelectCombobox
          className="w-full min-h-[40px] pointer-fine:min-h-9 pointer-fine:py-1.5 rounded-xl border px-3 py-2 text-sm glass-input text-[var(--color-text-primary)]"
          value={value}
          onChange={onChange}
          disabled={busy || disabled}
          ariaLabel={t("actorProfile")}
          items={[
            { value: "", label: busy ? t("loadingProfiles") : t("selectActorProfile") },
            ...profiles.map((profile) => ({
              value: actorProfileIdentityKey(profile),
              label: `${profile.name || profile.id} · ${runtimeProfileScopeLabel(profile, t)} · ${runtimeProfileRuntimeLabel(profile, structuredRole)}`,
              // A Profile on a retired runtime stays readable but cannot be chosen anew.
              ...(isRetiredRuntime(profile.runtime)
                ? { description: t("runtimeDetection.retiredOption"), disabled: true }
                : {}),
            })),
          ]}
          searchable
        />
        <OpenCodeManagedModelHint runtime={selected?.runtime} structuredRole={structuredRole} />
        {isWebModelRuntime(selected?.runtime) && (
          <p className="mt-2 text-sm text-[var(--color-text-secondary)]">
            {t("webModelProfileHint")}
          </p>
        )}
        {!busy && profiles.length === 0 && emptyHint ? (
          <p className="mt-1.5 text-[10px] leading-4 text-[var(--color-text-muted)]">{emptyHint}</p>
        ) : null}
      </div>

      {selected && detailsLabel ? (
        <Surface
          className="px-3 py-2.5 text-xs text-[var(--color-text-secondary)]"
          variant="subtle"
          radius="md"
          padding="none"
        >
          <div className="flex flex-wrap items-start justify-between gap-2">
            <div className="min-w-0">
              <div className="truncate font-medium">{selected.name || selected.id}</div>
              <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[var(--color-text-muted)]">
                <span>{runtimeProfileScopeLabel(selected, t)}</span>
                <span aria-hidden="true">·</span>
                <span>{runtimeProfileRuntimeLabel(selected, structuredRole)}</span>
              </div>
            </div>
          </div>
          {selectedCommand || hostNote ? (
            <details className="mt-2 border-t border-[var(--glass-border-subtle)] pt-2">
              <summary className="cursor-pointer select-none text-[11px] font-medium text-[var(--color-text-muted)] hover:text-[var(--color-text-secondary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45">
                {detailsLabel}
              </summary>
              {selectedCommand ? (
                <div className="mt-2 break-all font-mono leading-5">{selectedCommand}</div>
              ) : null}
              {hostNote ? (
                <p className="mt-2 leading-4 text-[var(--color-text-muted)]">{hostNote}</p>
              ) : null}
            </details>
          ) : null}
        </Surface>
      ) : selected ? (
        <Surface
          className="px-3 py-2 text-xs text-[var(--color-text-secondary)]"
          variant="subtle"
          radius="md"
          padding="none"
        >
          <div className="font-medium">{selected.name || selected.id}</div>
          <div className="mt-1">{runtimeProfileScopeLabel(selected, t)}</div>
          <div className="mt-1 flex flex-wrap items-center gap-2">
            <span>{runtimeProfileRuntimeLabel(selected, structuredRole)}</span>
          </div>
          {selectedCommand ? (
            <div className="mt-1 break-all font-mono">{selectedCommand}</div>
          ) : null}
          {hostNote ? (
            <p className="mt-2 leading-4 text-[var(--color-text-muted)]">{hostNote}</p>
          ) : null}
        </Surface>
      ) : null}
    </div>
  );
}

/** Under a member's start command: approvals stay off even when it leaves the option out. */
export function SkippedApprovalsNote({ runtime, command }: { runtime: string; command: string }) {
  const { t } = useTranslation("common");
  const note = skippedApprovalsNote(t, runtime, command);
  return note ? (
    <p className="mt-1.5 text-[10px] leading-4 text-[var(--color-text-muted)]">{note}</p>
  ) : null;
}

export function RuntimeCommandControl({
  runtime,
  command,
  defaultCommand,
  useDefaultCommand,
  disabled,
  description,
  onCommandChange,
  onUseDefaultCommandChange,
}: {
  runtime: string;
  command: string;
  defaultCommand: string;
  useDefaultCommand: boolean;
  disabled?: boolean;
  description?: string;
  onCommandChange: (command: string) => void;
  onUseDefaultCommandChange: (value: boolean) => void;
}) {
  const { t } = useTranslation("actors");
  const supportsDefaultCommand = runtime !== "custom" && !isWebModelRuntime(runtime);
  const showCommandEditor = runtime === "custom" || !supportsDefaultCommand || !useDefaultCommand;
  if (isWebModelRuntime(runtime)) return null;

  return (
    <div className="space-y-3">
      {supportsDefaultCommand ? (
        <label className="flex items-center gap-2 text-sm text-[var(--color-text-secondary)]">
          <input
            type="checkbox"
            checked={useDefaultCommand}
            onChange={(event) => onUseDefaultCommandChange(event.target.checked)}
            disabled={disabled}
          />
          {t("useRuntimeDefaultCommand")}
        </label>
      ) : null}

      {supportsDefaultCommand && useDefaultCommand && defaultCommand.trim() ? (
        <p className="break-all text-xs leading-5 text-[var(--color-text-muted)]">
          {t("default")} <code>{defaultCommand}</code>
        </p>
      ) : null}

      {showCommandEditor ? (
        <div>
          <label className="mb-2 block text-xs font-medium text-[var(--color-text-muted)]">
            {runtime === "custom" ? t("command") : t("customCommandOverride")}
          </label>
          <Input
            className="font-mono"
            value={command}
            onChange={(event) => onCommandChange(event.target.value)}
            placeholder={defaultCommand || "/path/to/custom-agent --option"}
            disabled={disabled}
            spellCheck={false}
          />
        </div>
      ) : null}

      {description ? (
        <p className="text-[10px] leading-4 text-[var(--color-text-muted)]">{description}</p>
      ) : null}
    </div>
  );
}
