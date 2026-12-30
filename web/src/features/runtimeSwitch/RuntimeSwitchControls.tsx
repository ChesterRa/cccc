import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { ModalFrame } from "../../components/modals/ModalFrame";
import { AcpRuntimeMode } from "../../components/modals/AcpRuntimeMode";
import { ActorWorkingDirectory } from "../../components/modals/ActorWorkingDirectory";
import { RuntimeSelector } from "../../components/modals/RuntimeSelector";
import { OpenCodeManagedModelHint } from "../../components/modals/RuntimeProfileControls";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import {
  commandOverrideForRuntime,
  runtimeCommandHint,
} from "../../components/modals/runtimeProfileControlsModel";
import {
  RuntimeProfilePicker,
  RuntimeConfigurationModePicker,
} from "../../components/modals/RuntimeProfileControls";
import { SelectCombobox } from "../../components/SelectCombobox";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { useModalA11y } from "../../hooks/useModalA11y";
import * as api from "../../services/api";
import { isDeviceSessionSource } from "../localSessions/remoteSessionPolicy";
import type { ApiResponse } from "../../services/api/base";
import { fetchLocalSessions } from "../../services/api/localSessions";
import { fetchDeviceSessionSources } from "../../services/api/sessionNodes";
import { useGroupStore } from "../../stores";
import {
  isWebModelRuntime,
  supportsAcpMode,
  SUPPORTED_RUNTIMES,
  type Actor,
  type ActorProfile,
  type DeviceSessionSource,
  type GroupDoc,
  type LocalSessionSource,
  type RuntimeInfo,
  type RuntimeMode,
  type SupportedRuntime,
} from "../../types";
import { actorGenerationIdentity } from "../../utils/actorIdentity";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { commandChangesWithMode, initialRuntimeMode } from "../../utils/runtimeModes";
import {
  joinRuntimeSentences,
  runtimeSwitchErrorMessage,
  runtimeSwitchStartError,
} from "./runtimeSwitchOutcome";
import { refreshRuntimeSwitchGroup } from "./runtimeSwitchState";

const MANAGED_RUNTIMES = SUPPORTED_RUNTIMES.filter((runtime) => !isWebModelRuntime(runtime));
const WEB_RUNTIMES = SUPPORTED_RUNTIMES.filter((runtime) => isWebModelRuntime(runtime));

export function RuntimeSwitchControls({
  groupId,
  actor,
  targetKind,
  isDark,
  dirty,
  disabled,
  runtimes,
  profiles,
  profilesBusy,
  onRequestProfiles,
  onSaveCurrentProfile,
  onOutcomeUnknown,
  onSwitched,
  onWebSetupReady,
  onCurrentSourceDirectory,
  scopes = [],
  activeScopeKey,
}: {
  groupId: string;
  actor: Actor;
  targetKind: "native" | "managed" | "web";
  isDark: boolean;
  dirty: boolean;
  disabled: boolean;
  runtimes: RuntimeInfo[];
  profiles: ActorProfile[];
  profilesBusy: boolean;
  onRequestProfiles?: () => Promise<void> | void;
  onSaveCurrentProfile?: () => Promise<boolean>;
  onOutcomeUnknown?: () => void;
  onSwitched?: () => void;
  onWebSetupReady?: (runtime: string) => void;
  onCurrentSourceDirectory?: (directory: string) => void;
  scopes?: NonNullable<GroupDoc["scopes"]>;
  activeScopeKey?: string;
}) {
  const { t } = useTranslation("actors");
  const [localSources, setLocalSources] = useState<LocalSessionSource[]>([]);
  const [deviceSources, setDeviceSources] = useState<DeviceSessionSource[]>([]);
  const [members, setMembers] = useState<Actor[] | null>(null);
  const [sourceId, setSourceId] = useState(actor.external_session_id || "");
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState(false);
  const [refreshKey, setRefreshKey] = useState(0);
  const [runtime, setRuntime] = useState<SupportedRuntime>(
    targetKind === "web" ? "web_model" : "codex",
  );
  const [runtimeMode, setRuntimeMode] = useState<RuntimeMode>("default");
  const [command, setCommand] = useState("");
  const [defaultScopeKey, setDefaultScopeKey] = useState(actor.default_scope_key || "");
  const [directoryBusy, setDirectoryBusy] = useState(false);
  const [configMode, setConfigMode] = useState<"custom" | "profile">("custom");
  const [profileKey, setProfileKey] = useState("");
  const [confirming, setConfirming] = useState(false);
  const [confirmedSession, setConfirmedSession] = useState<{
    request: api.ActorRuntimeSwitchRequest;
    actor: Actor;
    label: string;
    directory: string;
  } | null>(null);
  const [noStart, setNoStart] = useState(false);
  const [busy, setBusy] = useState(false);
  const [profileBusy, setProfileBusy] = useState(false);
  const [profileSaveFailed, setProfileSaveFailed] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [blocked, setBlocked] = useState(false);
  const [result, setResult] = useState<api.ActorRuntimeSwitchResult | null>(null);
  const runtimeDetectionStatus = useGroupStore((state) => state.runtimeDetectionStatus);

  useEffect(() => {
    if (targetKind !== "native") return;
    let active = true;
    setLoading(true);
    setLoadError(false);
    setLocalSources([]);
    setDeviceSources([]);
    setMembers(null);
    const load = <T,>(request: Promise<ApiResponse<T>>, accept: (result: T) => void) =>
      request
        .then((response) => {
          if (!active) return;
          if (response.ok) accept(response.result);
          else setLoadError(true);
        })
        .catch(() => {
          if (active) setLoadError(true);
        });
    void Promise.all([
      load(fetchLocalSessions(), ({ sources }) => {
        const local = sources.filter((source) => !isDeviceSessionSource(source));
        setLocalSources(local);
        onCurrentSourceDirectory?.(
          local.find((source) => source.source_id === actor.external_session_id)?.cwd || "",
        );
      }),
      load(fetchDeviceSessionSources(), ({ sources }) => setDeviceSources(sources)),
      load(api.fetchActors(groupId, false, { noCache: true }), ({ actors }) => setMembers(actors)),
    ]).then(() => {
      if (active) setLoading(false);
    });
    return () => {
      active = false;
    };
  }, [
    actor.external_session_id,
    actor.id,
    groupId,
    onCurrentSourceDirectory,
    refreshKey,
    targetKind,
  ]);

  const choices = [...localSources, ...deviceSources].map((source) => {
    const owner = members?.find(
      (member) => member.id !== actor.id && member.external_session_id === source.source_id,
    );
    const device = isDeviceSessionSource(source);
    const sessionTarget = device
      ? source.source_revision && {
          kind: "device" as const,
          source_id: source.source_id,
          expected_source_revision: source.source_revision,
        }
      : source.native_session_id && {
          kind: "native" as const,
          source_id: source.source_id,
          expected_native_session_id: source.native_session_id,
        };
    const ownerName =
      owner?.title && owner.title !== owner.id ? `${owner.title} (${owner.id})` : owner?.id;
    return {
      value: source.source_id,
      label: [
        device ? source.node_name || source.node_id : "",
        source.runtime,
        source.title || (device ? source.source_id : source.native_session_id),
      ]
        .filter(Boolean)
        .join(" · "),
      description: [
        source.cwd,
        owner ? t("runtimeSwitch.sourceInUse", { name: ownerName }) : "",
        !source.connected ? t("runtimeSwitch.sourceOffline") : "",
      ]
        .filter(Boolean)
        .join(" · "),
      disabled: Boolean(owner || !source.connected || !sessionTarget),
      directory: source.cwd,
      target:
        members && !owner && source.connected && source.source_id !== actor.external_session_id
          ? sessionTarget || undefined
          : undefined,
    };
  });
  const selectedSource = choices.find((source) => source.value === sourceId);
  const availableProfiles = profiles.filter(
    (profile) => isWebModelRuntime(profile.runtime) === (targetKind === "web"),
  );
  const selectedProfile = availableProfiles.find(
    (profile) => actorProfileIdentityKey(profile) === profileKey,
  );
  const nativeAccessPaused = Boolean(actor.external_session_id) && actor.enabled === false;
  const linkedProfile = profiles.find(
    (profile) =>
      profile.id === actor.profile_id &&
      (profile.scope || "global") === (actor.profile_scope || "global") &&
      (profile.owner_id || "") === (actor.profile_owner || ""),
  );
  const generation = actorGenerationIdentity(actor);
  const expectedUpdatedAt = actor.updated_at;
  const runtimeInfo = runtimes.find((item) => item.name === runtime);
  const commandHint = runtimeCommandHint(runtime, runtimeMode, runtimeInfo?.recommended_command);
  const savedCommand = commandOverrideForRuntime(
    runtime,
    runtimeMode,
    command.trim() || commandHint,
  );
  const detection = runtimeDetectionKey(runtime, runtimeInfo, runtimeDetectionStatus, runtimeMode);
  // A checked runtime may use its recommended command; an explicit command
  // remains usable when automatic detection cannot establish availability.
  const runtimeReady = targetKind === "web" || detection === "detected" || Boolean(command.trim());
  const scopeUnavailable =
    targetKind === "managed" &&
    Boolean(defaultScopeKey && !scopes.some((scope) => scope.scope_key === defaultScopeKey));
  const target =
    targetKind === "native"
      ? selectedSource?.target
      : configMode === "profile"
        ? selectedProfile && Number.isInteger(selectedProfile.revision)
          ? {
              kind: "managed" as const,
              patch: {
                runtime: String(selectedProfile.runtime),
                ...(targetKind === "managed" && defaultScopeKey !== (actor.default_scope_key || "")
                  ? { default_scope_key: defaultScopeKey }
                  : {}),
              },
              profile_id: selectedProfile.id,
              profile_scope: selectedProfile.scope || "global",
              profile_owner: selectedProfile.owner_id || undefined,
              expected_profile_revision: selectedProfile.revision,
              start: !(noStart || nativeAccessPaused),
            }
          : undefined
        : runtime && runtimeReady
          ? {
              kind: "managed" as const,
              patch: {
                runtime,
                ...(targetKind === "managed"
                  ? {
                      runtime_mode: supportsAcpMode(runtime)
                        ? runtimeMode
                        : ("default" as RuntimeMode),
                      command: savedCommand,
                    }
                  : {}),
                ...(targetKind === "managed" && defaultScopeKey !== (actor.default_scope_key || "")
                  ? { default_scope_key: defaultScopeKey }
                  : {}),
              },
              start: !(noStart || nativeAccessPaused),
            }
          : undefined;

  const request: api.ActorRuntimeSwitchRequest | undefined =
    target && generation !== undefined && expectedUpdatedAt !== undefined
      ? {
          expected_actor_generation: generation,
          expected_actor_updated_at: expectedUpdatedAt,
          ...(actor.external_session_id ? { expected_source_id: actor.external_session_id } : {}),
          target,
        }
      : undefined;
  const submit = async () => {
    const args = targetKind === "native" ? confirmedSession?.request : request;
    if (!args || busy || blocked) return;
    setBusy(true);
    setError("");
    let setupRuntime = "";
    try {
      const response = await api.switchActorRuntime(groupId, actor.id, args);
      if (!response.ok) {
        const code = response.error.code;
        const unknown = code === "actor_switch_unknown";
        if (unknown || code === "actor_switch_conflict") {
          setBlocked(true);
          onOutcomeUnknown?.();
        }
        const details = response.error.details;
        const cause =
          details && typeof details === "object" && "cause" in details ? details.cause : null;
        const reselect =
          args.target.kind === "device" &&
          [code, cause].some(
            (value) =>
              value === "local_session_source_changed" || value === "local_session_offline",
          );
        if (reselect) {
          setSourceId("");
          setDeviceSources([]);
        }
        const error = reselect
          ? { ...response.error, message: t("runtimeSwitch.reselectDeviceSource") }
          : response.error;
        setError(runtimeSwitchErrorMessage(error, t));
      } else {
        setResult(response.result);
        onSwitched?.();
        if (
          response.result.completion === "done" &&
          isWebModelRuntime(response.result.to.runtime) &&
          response.result.from.runtime !== response.result.to.runtime
        )
          setupRuntime = response.result.to.runtime;
      }
    } catch {
      setBlocked(true);
      onOutcomeUnknown?.();
      setError(t("runtimeSwitch.unknown"));
    } finally {
      try {
        await refreshRuntimeSwitchGroup(groupId);
        if (setupRuntime) onWebSetupReady?.(setupRuntime);
      } catch {
        setMessage(t("runtimeSwitch.refreshFailed"));
      }
      setBusy(false);
      setConfirming(false);
      setConfirmedSession(null);
    }
  };

  return (
    <div className="space-y-4">
      {targetKind === "native" ? (
        <div className="space-y-2">
          <label className="block text-xs font-medium text-[var(--color-text-muted)]">
            {t("runtimeSwitch.source")}
          </label>
          <SelectCombobox
            value={sourceId}
            onChange={setSourceId}
            ariaLabel={t("runtimeSwitch.source")}
            placeholder={t("runtimeSwitch.chooseSource")}
            emptyText={t("runtimeSwitch.sourceEmpty")}
            searchable
            disabled={disabled || busy || !members || blocked || Boolean(result)}
            items={choices}
            className="w-full min-h-11 rounded-xl border px-4 py-2.5 text-sm pointer-fine:min-h-9 pointer-fine:py-1.5 glass-input text-[var(--color-text-primary)]"
            contentClassName="[&_[role=option]_.truncate]:whitespace-normal"
          />
          {/* An empty list cannot be opened, so say here why there is nothing to choose. */}
          <p className="text-xs text-[var(--color-text-muted)]">
            {members && !loading && !loadError && choices.length === 0
              ? t("runtimeSwitch.sourceEmpty")
              : t("runtimeSwitch.sourceHint")}
          </p>
          {loadError ? (
            <p role="alert" className="text-xs text-rose-600 dark:text-rose-400">
              {t("runtimeSwitch.sourceLoadFailed")}
            </p>
          ) : null}
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={loading || busy || disabled}
            onClick={() => setRefreshKey((value) => value + 1)}
          >
            {t("runtimeSwitch.refreshSources")}
          </Button>
        </div>
      ) : (
        <div className="space-y-4">
          <RuntimeConfigurationModePicker
            value={configMode}
            disabled={disabled || busy || Boolean(result)}
            onChange={(mode) => {
              setConfigMode(mode);
              if (mode === "profile") void onRequestProfiles?.();
            }}
          />
          {configMode === "profile" ? (
            <RuntimeProfilePicker
              value={profileKey}
              profiles={availableProfiles}
              busy={profilesBusy}
              disabled={disabled || busy || Boolean(result)}
              onChange={setProfileKey}
            />
          ) : (
            <div className="space-y-3">
              <RuntimeSelector
                value={runtime}
                runtimeMode={runtimeMode}
                disabled={disabled || busy || Boolean(result)}
                allowedRuntimes={targetKind === "web" ? WEB_RUNTIMES : MANAGED_RUNTIMES}
                onChange={(value) => {
                  const next = value as SupportedRuntime;
                  const nextMode = initialRuntimeMode(next);
                  setRuntime(next);
                  setRuntimeMode(nextMode);
                  setCommand(
                    runtimeCommandHint(
                      next,
                      nextMode,
                      runtimes.find((item) => item.name === next)?.recommended_command,
                    ),
                  );
                }}
                ariaLabel={t("runtimeSwitch.targetRuntime")}
              />
              {targetKind === "managed" && supportsAcpMode(runtime) ? (
                <AcpRuntimeMode
                  runtime={runtime}
                  value={runtimeMode}
                  onChange={(mode) => {
                    setRuntimeMode(mode);
                    if (commandChangesWithMode(runtime) && command.trim() === commandHint) {
                      setCommand(runtimeCommandHint(runtime, mode));
                    }
                  }}
                  disabled={disabled || busy}
                />
              ) : null}
              {targetKind === "managed" ? (
                <label className="block space-y-2 text-xs font-medium text-[var(--color-text-muted)]">
                  <span>{t("runtimeSwitch.command")}</span>
                  <Input
                    value={command}
                    onChange={(event) => setCommand(event.target.value)}
                    placeholder={commandHint}
                    disabled={disabled || busy || Boolean(result)}
                  />
                  {runtime === "kilo" ? <OpenCodeManagedModelHint runtime={runtime} /> : null}
                </label>
              ) : null}
            </div>
          )}
          {targetKind === "managed" ? (
            <>
              <p className="text-xs leading-5 text-[var(--color-text-muted)]">
                {t("runtimeSwitch.newSecrets")}
              </p>
              <ActorWorkingDirectory
                groupId={groupId}
                scopes={scopes}
                activeScopeKey={activeScopeKey}
                value={defaultScopeKey}
                onChange={setDefaultScopeKey}
                onBusyChange={setDirectoryBusy}
                disabled={disabled || busy || Boolean(result)}
                hint={t("workingDirectoryEditHint")}
              />
            </>
          ) : null}
        </div>
      )}
      {generation === undefined || expectedUpdatedAt === undefined ? (
        <p role="alert" className="text-xs text-rose-600 dark:text-rose-400">
          {t("runtimeSwitch.identityMissing")}
        </p>
      ) : null}
      {message ? (
        <p role="status" className="text-xs text-[var(--color-text-secondary)]">
          {message}
        </p>
      ) : null}
      {error ? (
        <p role="alert" className="text-xs text-rose-600 dark:text-rose-400">
          {error}
        </p>
      ) : null}
      {result ? (
        <div role="status" className="space-y-1 text-xs text-[var(--color-text-secondary)]">
          <p>{t("runtimeSwitch.completed")}</p>
          {result.completion === "pending" ? <p>{t("runtimeSwitch.pending")}</p> : null}
          {result.start === "error" ? (
            <p>{runtimeSwitchStartError(result.start_error, (key) => t(key))}</p>
          ) : null}
          {result.start === "pending" ? <p>{t("runtimeSwitch.startPending")}</p> : null}
          {result.start === "stopped" ? <p>{t("runtimeSwitch.stopped")}</p> : null}
          {result.access_paused ? <p>{t("runtimeSwitch.accessPaused")}</p> : null}
          {result.completion === "done" &&
          isWebModelRuntime(result.to.runtime) &&
          result.from.runtime !== result.to.runtime ? (
            <p>{t("runtimeSwitch.webConnectionRequired")}</p>
          ) : null}
        </div>
      ) : (
        <Button
          type="button"
          disabled={disabled || busy || directoryBusy || scopeUnavailable || blocked || !request}
          onClick={() => {
            setError("");
            setMessage("");
            if (dirty) {
              setError(t("runtimeSwitch.dirty"));
              return;
            }
            if (targetKind === "native" && selectedSource && request) {
              setConfirmedSession({
                request,
                actor,
                label: selectedSource.label,
                directory: selectedSource.directory,
              });
            }
            setConfirming(true);
          }}
        >
          {t("runtimeSwitch.switch")}
        </Button>
      )}
      {confirming
        ? createPortal(
            <RuntimeSwitchConfirm
              isDark={isDark}
              actor={confirmedSession?.actor ?? actor}
              targetLabel={
                targetKind === "native"
                  ? confirmedSession?.label || ""
                  : configMode === "profile"
                    ? selectedProfile?.name?.trim() || selectedProfile?.id || runtime
                    : runtime
              }
              targetDirectory={
                targetKind === "native"
                  ? confirmedSession?.directory
                  : targetKind === "managed"
                    ? scopes.find(
                        (scope) => scope.scope_key === (defaultScopeKey || activeScopeKey),
                      )?.url
                    : undefined
              }
              targetKind={targetKind}
              noStart={noStart || nativeAccessPaused}
              startLocked={nativeAccessPaused}
              onNoStart={setNoStart}
              busy={busy || profileBusy}
              confirmDisabled={profileSaveFailed}
              message={message}
              onCancel={() => {
                setConfirming(false);
                setConfirmedSession(null);
                setProfileSaveFailed(false);
                setMessage("");
              }}
              onConfirm={() => void submit()}
              onSaveProfile={
                onSaveCurrentProfile && !actor.profile_id
                  ? async () => {
                      setProfileBusy(true);
                      try {
                        const saved = await onSaveCurrentProfile();
                        setProfileSaveFailed(!saved);
                        setMessage(
                          t(
                            saved
                              ? "runtimeSwitch.profileSaved"
                              : "runtimeSwitch.profileSaveFailed",
                          ),
                        );
                      } catch {
                        setProfileSaveFailed(true);
                        setMessage(t("runtimeSwitch.profileSaveFailed"));
                      } finally {
                        setProfileBusy(false);
                      }
                    }
                  : undefined
              }
              linkedProfileName={linkedProfile?.name || actor.profile_id}
            />,
            document.body,
          )
        : null}
    </div>
  );
}

export function RuntimeSwitchConfirm({
  isDark,
  actor,
  targetLabel,
  targetDirectory,
  targetKind,
  noStart,
  onNoStart,
  busy,
  message,
  onCancel,
  onConfirm,
  onSaveProfile,
  profileToCustom = false,
  keepCustomSecrets = false,
  secretKeys = [],
  confirmDisabled = false,
  linkedProfileName,
  startLocked = false,
}: {
  isDark: boolean;
  actor: Actor;
  targetLabel: string;
  targetDirectory?: string;
  targetKind: "native" | "managed" | "web";
  noStart: boolean;
  onNoStart: (value: boolean) => void;
  busy: boolean;
  message: string;
  onCancel: () => void;
  onConfirm: () => void;
  onSaveProfile?: () => Promise<void>;
  profileToCustom?: boolean;
  keepCustomSecrets?: boolean;
  secretKeys?: string[];
  confirmDisabled?: boolean;
  linkedProfileName?: string;
  startLocked?: boolean;
}) {
  const { t } = useTranslation("actors");
  const { modalRef } = useModalA11y(true, () => {
    if (!busy) onCancel();
  });
  const leavingNative = Boolean(actor.external_session_id);
  const leavingWeb = !leavingNative && isWebModelRuntime(actor.runtime);
  return (
    <ModalFrame
      isDark={isDark}
      onClose={onCancel}
      closeDisabled={busy}
      modalRef={modalRef}
      titleId="runtime-switch-confirm-title"
      title={t("runtimeSwitch.confirmTitle")}
      closeAriaLabel={t("common:close")}
      panelClassName="w-full sm:max-w-xl sm:max-h-[80dvh]"
      surface="solid"
      footerActions={
        <div className="flex flex-wrap items-center justify-end gap-2">
          {!leavingNative &&
          !leavingWeb &&
          (targetKind === "native" || targetKind === "web") &&
          onSaveProfile ? (
            <Button
              type="button"
              variant="outline"
              className="mr-auto"
              disabled={busy}
              onClick={() => void onSaveProfile()}
            >
              {t("runtimeSwitch.saveProfile")}
            </Button>
          ) : null}
          <Button type="button" variant="outline" disabled={busy} onClick={onCancel}>
            {t("common:cancel")}
          </Button>
          <Button type="button" disabled={busy || confirmDisabled} onClick={onConfirm}>
            {t(busy ? "runtimeSwitch.switching" : "runtimeSwitch.confirm")}
          </Button>
        </div>
      }
    >
      <div className="min-h-0 space-y-3 overflow-auto p-4 text-sm sm:p-5">
        <p>{t("runtimeSwitch.preserve")}</p>
        <p className="rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-3 py-2">
          {t("runtimeSwitch.transition", {
            from: `${t(leavingNative ? "runtimeSwitch.native" : leavingWeb ? "runtimeSwitch.web" : "runtimeSwitch.managed")} · ${actor.runtime}`,
            to: `${t(targetKind === "native" ? "runtimeSwitch.native" : targetKind === "web" ? "runtimeSwitch.web" : "runtimeSwitch.managed")} · ${targetLabel}`,
          })}
          {targetDirectory ? (
            <span className="mt-1 block break-all text-xs text-[var(--color-text-secondary)]">
              {t("workingDirectory")}: {targetDirectory}
            </span>
          ) : null}
        </p>
        <SettingsNotice tone="warning" className="break-words">
          {joinRuntimeSentences([
            t(
              leavingNative
                ? "runtimeSwitch.oldNative"
                : leavingWeb
                  ? "runtimeSwitch.oldWeb"
                  : "runtimeSwitch.oldManaged",
            ),
            !leavingNative && targetKind === "native" && actor.profile_id
              ? t("runtimeSwitch.unlinkProfile", { name: linkedProfileName || actor.profile_id })
              : "",
            !leavingNative && targetKind === "native" && !actor.profile_id
              ? t(leavingWeb ? "runtimeSwitch.clearWebConfig" : "runtimeSwitch.clearCustomManaged")
              : "",
            !leavingNative && !leavingWeb && targetKind === "native" && !actor.profile_id
              ? t("runtimeSwitch.profileHint")
              : "",
            !leavingNative && !leavingWeb && targetKind === "web" && !actor.profile_id
              ? t("runtimeSwitch.managedToWeb")
              : "",
            !leavingNative && !leavingWeb && targetKind === "web" && actor.profile_id
              ? t("runtimeSwitch.managedProfileToWeb")
              : "",
            !leavingNative && !leavingWeb && targetKind === "web" && !actor.profile_id
              ? t("runtimeSwitch.profileHint")
              : "",
            profileToCustom ? t("runtimeSwitch.clearDormantSecrets") : "",
            keepCustomSecrets ? t("runtimeSwitch.keepSecrets") : "",
            keepCustomSecrets && secretKeys.length
              ? t("runtimeSwitch.secretKeys", { keys: secretKeys.join(", ") })
              : "",
          ])}
          <p className="mt-1.5">
            <strong>{t("runtimeSwitch.checkProgress")}</strong> {t("runtimeSwitch.noResend")}
          </p>
        </SettingsNotice>
        {actor.enabled === false && (leavingNative || targetKind === "native") ? (
          <p className="text-xs text-[var(--color-text-secondary)]">
            {t(
              targetKind !== "native"
                ? "runtimeSwitch.pausedNativeToManaged"
                : "runtimeSwitch.pausedNativeTarget",
            )}
          </p>
        ) : null}
        {targetKind !== "native" ? (
          <label className="flex items-start gap-2 text-xs">
            <input
              type="checkbox"
              checked={noStart}
              onChange={(event) => onNoStart(event.target.checked)}
              disabled={busy || startLocked}
            />
            {t(targetKind === "web" ? "runtimeSwitch.noStartWeb" : "runtimeSwitch.noStart")}
          </label>
        ) : null}
        {message ? (
          <p role="status" className="text-xs">
            {message}
          </p>
        ) : null}
      </div>
    </ModalFrame>
  );
}
