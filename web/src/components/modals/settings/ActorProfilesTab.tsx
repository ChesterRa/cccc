import { useModalA11y } from "../../../hooks/useModalA11y";
import { isRetiredRuntime, supportsAcpMode } from "../../../types";
import { AcpRuntimeMode } from "../AcpRuntimeMode";
import { isWebModelRuntime } from "../../../types";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ActorProfile, ActorProfileUsage } from "../../../types";
import * as api from "../../../services/api";
import { parsePrivateEnvSetText, parsePrivateEnvUnsetText } from "../../../utils/privateEnvInput";
import { formatCapabilityIdInput, parseCapabilityIdInput } from "../../../utils/capabilityAutoload";
import { useGroupStore } from "../../../stores";
import { actorProfileMatchesRef } from "../../../utils/actorProfiles";
import {
  dangerButtonClass,
  inputClass,
  labelClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsDialogBodyClass,
  settingsDialogFooterClass,
  settingsDialogHeaderClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspacePanelClass,
  settingsWorkspaceSectionClass,
  settingsWorkspaceShellClass,
} from "./types";
import { CapabilityPicker } from "../../CapabilityPicker";
import { SettingsNotice } from "./SettingsKit";
import { SelectCombobox } from "../../SelectCombobox";
import { BodyPortal } from "../../ui/BodyPortal";
import {
  defaultCommandForRuntime,
  formatRuntimeCommand,
  runtimeProfileRuntimeLabel,
  supportsRuntimeDefaultCommand,
} from "../runtimeProfileControlsModel";
import { RuntimeSelector } from "../RuntimeSelector";
import { SkippedApprovalsNote } from "../RuntimeProfileControls";
import { structuredVoiceRuntimes } from "../../../features/voice/voiceRuntimeOptions";
import { initialRuntimeMode } from "../../../utils/runtimeModes";
import { useScrimEntry } from "../../ui/useScrimEntry";

interface ActorProfilesTabProps {
  isDark: boolean;
  isActive: boolean;
  scope: "global" | "my";
  editorOnly?: boolean;
  structuredOnly?: boolean;
  editorRequest?: { profile?: ActorProfile; nonce: number; defaultName?: string };
  onEditorClose?: () => void;
  onSaved?: (profile: ActorProfile) => void;
}

type EditorState = {
  id: string;
  revision: number;
  name: string;
  runtime: string;
  runtimeMode: "default" | "acp";
  command: string;
  useDefaultCommand: boolean;
  submit: "enter" | "newline" | "none";
  capabilityAutoloadText: string;
  capabilityDefaultScope: "actor" | "session";
  capabilitySessionTtlSeconds: number;
};

function buildEditor(profile?: ActorProfile | null): EditorState {
  const runtime = String(profile?.runtime || "codex");
  const command = formatRuntimeCommand(profile?.command);
  const runtimeMode = profile?.runtime_mode || "default";
  const defaultCommand = defaultCommandForRuntime(runtime, runtimeMode);
  const useDefaultCommand =
    supportsRuntimeDefaultCommand(runtime) &&
    (!command.trim() ||
      // A retired runtime's saved command is saved back exactly as written.
      (!isRetiredRuntime(runtime) && command.trim() === defaultCommand));
  return {
    id: String(profile?.id || ""),
    revision: Number(profile?.revision || 0),
    name: String(profile?.name || ""),
    runtime,
    runtimeMode,
    command,
    useDefaultCommand,
    submit: String(profile?.submit || "enter") as "enter" | "newline" | "none",
    capabilityAutoloadText: formatCapabilityIdInput(
      profile?.capability_defaults?.autoload_capabilities,
    ),
    capabilityDefaultScope:
      String(profile?.capability_defaults?.default_scope || "actor")
        .trim()
        .toLowerCase() === "session"
        ? "session"
        : "actor",
    capabilitySessionTtlSeconds: Math.max(
      60,
      Number(profile?.capability_defaults?.session_ttl_seconds || 3600),
    ),
  };
}

export function ActorProfilesTab({
  isDark,
  isActive,
  scope,
  editorOnly = false,
  structuredOnly = false,
  editorRequest,
  onEditorClose,
  onSaved,
}: ActorProfilesTabProps) {
  const { t } = useTranslation("settings");
  const groups = useGroupStore((s) => s.groups);
  const refreshGroups = useGroupStore((s) => s.refreshGroups);
  const refreshActors = useGroupStore((s) => s.refreshActors);
  const [profiles, setProfiles] = useState<ActorProfile[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [query, setQuery] = useState("");
  const [usageBusyProfileId, setUsageBusyProfileId] = useState("");

  const [editorOpen, setEditorOpen] = useState(false);
  const editorScrimRef = useScrimEntry<HTMLDivElement>(editorOpen);
  const editorVisit = useRef(0);
  const listVisit = useRef(0);
  const usageVisit = useRef(0);
  useEffect(
    () => () => {
      editorVisit.current += 1;
      listVisit.current += 1;
      usageVisit.current += 1;
    },
    [],
  );
  const [editorBusy, setEditorBusy] = useState(false);
  const [editorErr, setEditorErr] = useState("");
  const [editor, setEditor] = useState<EditorState>(buildEditor());
  const [secretKeys, setSecretKeys] = useState<string[]>([]);
  const [secretMasks, setSecretMasks] = useState<Record<string, string>>({});
  const [secretSetText, setSecretSetText] = useState("");
  const [secretUnsetText, setSecretUnsetText] = useState("");
  const [secretClear, setSecretClear] = useState(false);
  const [duplicateSourceProfileId, setDuplicateSourceProfileId] = useState("");
  const [sessionUserId, setSessionUserId] = useState("");
  // The editor as it opened, set in the same update as the editor. Closing discards
  // edits and typed secrets, so a click outside or Esc closes only an unchanged editor; a
  // changed one closes by its close key or Cancel.
  const [editorBaseline, setEditorBaseline] = useState("");
  const editorChanged =
    JSON.stringify(editor) !== editorBaseline ||
    Boolean(secretSetText.trim() || secretUnsetText.trim() || secretClear);

  const isMyScope = scope === "my";
  const profileScope: api.ProfileScope = isMyScope ? "user" : "global";
  const profileLookup = useMemo(
    () => ({ scope: profileScope, ownerId: isMyScope ? sessionUserId.trim() : "" }),
    [isMyScope, profileScope, sessionUserId],
  );

  const filtered = useMemo(() => {
    if (!profiles) return [];
    const q = query.trim().toLowerCase();
    if (!q) return profiles;
    return profiles.filter((item) => {
      const name = String(item.name || "").toLowerCase();
      const id = String(item.id || "").toLowerCase();
      const rt = String(item.runtime || "").toLowerCase();
      return name.includes(q) || id.includes(q) || rt.includes(q);
    });
  }, [profiles, query]);

  const duplicateSourceLabel = useMemo(() => {
    const sourceId = duplicateSourceProfileId.trim();
    if (!sourceId) return "";
    const profile = profiles?.find((item) => String(item.id || "").trim() === sourceId);
    if (!profile) return sourceId;
    return String(profile.name || profile.id || sourceId).trim() || sourceId;
  }, [duplicateSourceProfileId, profiles]);

  const editorSupportsDefaultCommand = useMemo(
    () => supportsRuntimeDefaultCommand(editor.runtime),
    [editor.runtime],
  );
  const editorDefaultCommand = useMemo(
    () => defaultCommandForRuntime(editor.runtime, editor.runtimeMode),
    [editor.runtime, editor.runtimeMode],
  );

  const ensureSessionContext = async (isCurrent: () => boolean = () => true) => {
    try {
      const resp = await api.fetchWebAccessSession();
      if (!isCurrent()) return null;
      if (!resp.ok) {
        setSessionUserId("");
        return null;
      }
      const session = resp.result?.web_access_session ?? null;
      const userId = String(session?.user_id || "").trim();
      const signedIn = Boolean(session?.current_browser_signed_in);
      setSessionUserId(userId);
      return { userId, signedIn };
    } catch {
      if (isCurrent()) setSessionUserId("");
      return null;
    }
  };

  const scopeRequestError = (code: string | undefined, fallback: string) => {
    const normalized = String(code || "").trim();
    if (isMyScope && (normalized === "unauthorized" || normalized === "permission_denied")) {
      return t("actorProfiles.myProfilesLoginRequired");
    }
    return fallback;
  };

  const closeEditor = () => {
    if (editorBusy) return;
    editorVisit.current += 1;
    setSecretKeys([]);
    setSecretMasks({});
    setDuplicateSourceProfileId("");
    setEditorOpen(false);
    onEditorClose?.();
  };
  const { modalRef: editorRef } = useModalA11y(editorOpen, () => {
    if (!editorChanged) closeEditor();
  });

  const editorModal = editorOpen ? (
    <div
      className="fixed inset-0 z-[1000] flex items-stretch justify-center p-3 sm:items-center"
      ref={editorRef}
      role="dialog"
      aria-modal="true"
    >
      <div
        ref={editorScrimRef}
        className="absolute inset-0 glass-overlay"
        onPointerDown={editorChanged ? undefined : closeEditor}
      />
      <div className="glass-modal relative flex h-full w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-[var(--glass-border-subtle)] shadow-2xl sm:h-auto sm:max-h-[calc(100dvh-2rem)]">
        <div className={settingsDialogHeaderClass}>
          <div className="text-base font-semibold text-[var(--color-text-primary)]">
            {editor.id ? t("actorProfiles.editTitle") : t("actorProfiles.newTitle")}
          </div>
          <button
            type="button"
            onClick={closeEditor}
            className={`${secondaryButtonClass("sm")} ml-auto`}
          >
            {t("common:close")}
          </button>
        </div>
        <div className={`${settingsDialogBodyClass} space-y-4`}>
          {editorErr ? (
            <SettingsNotice tone="error" className="break-words">
              {editorErr}
            </SettingsNotice>
          ) : null}

          <div>
            <label className={labelClass()}>{t("actorProfiles.name")}</label>
            <input
              value={editor.name}
              onChange={(e) => setEditor((prev) => ({ ...prev, name: e.target.value }))}
              className={inputClass()}
            />
          </div>

          <div>
            <div>
              <label className={labelClass()}>{t("actorProfiles.runtime")}</label>
              <RuntimeSelector
                value={editor.runtime}
                allowedRuntimes={structuredOnly ? structuredVoiceRuntimes : undefined}
                runtimeMode={editor.runtimeMode}
                allowUndetected
                disabled={editorBusy}
                onChange={(value) => {
                  const nextRuntime = String(value || "");
                  setEditor((prev) => {
                    const supportsDefault = supportsRuntimeDefaultCommand(nextRuntime);
                    // A retired runtime's command never carries over to its replacement.
                    const fromRetired = isRetiredRuntime(prev.runtime);
                    const useDefault = prev.useDefaultCommand || fromRetired;
                    return {
                      ...prev,
                      runtime: nextRuntime,
                      runtimeMode:
                        structuredOnly && supportsAcpMode(nextRuntime)
                          ? "acp"
                          : initialRuntimeMode(nextRuntime),
                      useDefaultCommand: supportsDefault ? useDefault : false,
                      command: (supportsDefault && useDefault) || fromRetired ? "" : prev.command,
                    };
                  });
                }}
                ariaLabel={t("actorProfiles.runtime")}
                className={inputClass()}
              />
            </div>
          </div>

          {!structuredOnly &&
            supportsAcpMode(editor.runtime) &&
            !isRetiredRuntime(editor.runtime) && (
              <AcpRuntimeMode
                runtime={editor.runtime}
                value={editor.runtimeMode}
                onChange={(runtimeMode) => setEditor((prev) => ({ ...prev, runtimeMode }))}
                disabled={editorBusy}
              />
            )}
          {!isWebModelRuntime(editor.runtime) && (
            <>
              <div>
                <label className={labelClass()}>{t("actorProfiles.commandOverrideOptional")}</label>
                {editorSupportsDefaultCommand ? (
                  <label className="inline-flex items-center gap-2 text-xs mb-2 text-[var(--color-text-secondary)]">
                    <input
                      type="checkbox"
                      checked={editor.useDefaultCommand}
                      onChange={(e) => {
                        const checked = e.target.checked;
                        setEditor((prev) => ({
                          ...prev,
                          useDefaultCommand: checked,
                          command: checked ? "" : prev.command,
                        }));
                      }}
                    />
                    {t("actorProfiles.useRuntimeDefaultCommand")}
                  </label>
                ) : null}
                {!editorSupportsDefaultCommand || !editor.useDefaultCommand ? (
                  <input
                    value={editor.command}
                    onChange={(e) => setEditor((prev) => ({ ...prev, command: e.target.value }))}
                    className={`${inputClass()} font-mono`}
                    placeholder={editorDefaultCommand || "codex"}
                  />
                ) : null}
                <SkippedApprovalsNote runtime={editor.runtime} command={editor.command} />
                {editorSupportsDefaultCommand && editorDefaultCommand ? (
                  <div className="text-[0.625rem] mt-1 text-[var(--color-text-muted)]">
                    {editor.useDefaultCommand
                      ? t("actorProfiles.usingRuntimeDefaultCommand")
                      : t("actorProfiles.default")}{" "}
                    <code className="px-1 rounded bg-[var(--color-bg-secondary)]">
                      {editorDefaultCommand}
                    </code>
                  </div>
                ) : null}
              </div>

              <div>
                <label className={labelClass()}>{t("actorProfiles.submit")}</label>
                <SelectCombobox
                  items={[
                    { value: "enter", label: "Enter" },
                    { value: "newline", label: "Newline" },
                    { value: "none", label: "None" },
                  ]}
                  value={editor.submit}
                  onChange={(value) =>
                    setEditor((prev) => ({
                      ...prev,
                      submit: value as "enter" | "newline" | "none",
                    }))
                  }
                  ariaLabel={t("actorProfiles.submit")}
                  className={inputClass()}
                />
              </div>
            </>
          )}
          <div className={settingsWorkspaceSectionClass}>
            <div className="text-sm font-semibold text-[var(--color-text-primary)]">
              {t("actorProfiles.capabilityDefaults")}
            </div>
            <div className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("actorProfiles.capabilityDefaultsHint")}
            </div>
            <div className="mt-3">
              <CapabilityPicker
                isDark={isDark}
                value={parseCapabilityIdInput(editor.capabilityAutoloadText)}
                onChange={(next) =>
                  setEditor((prev) => ({
                    ...prev,
                    capabilityAutoloadText: formatCapabilityIdInput(next),
                  }))
                }
                disabled={editorBusy}
                label={t("actorProfiles.autoloadCapabilities")}
              />
            </div>
            <div className="mt-3 grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div>
                <label className={labelClass()}>{t("actorProfiles.autoloadScope")}</label>
                <SelectCombobox
                  items={[
                    { value: "actor", label: t("actorProfiles.autoloadScopeActor") },
                    { value: "session", label: t("actorProfiles.autoloadScopeSession") },
                  ]}
                  value={editor.capabilityDefaultScope}
                  onChange={(value) =>
                    setEditor((prev) => ({
                      ...prev,
                      capabilityDefaultScope: value === "session" ? "session" : "actor",
                    }))
                  }
                  ariaLabel={t("actorProfiles.autoloadScope")}
                  className={inputClass()}
                />
              </div>
              <div>
                <label className={labelClass()}>{t("actorProfiles.sessionTtlSeconds")}</label>
                <input
                  type="number"
                  min={60}
                  step={60}
                  value={String(editor.capabilitySessionTtlSeconds || 3600)}
                  onChange={(e) =>
                    setEditor((prev) => ({
                      ...prev,
                      capabilitySessionTtlSeconds: Math.max(60, Number(e.target.value || 3600)),
                    }))
                  }
                  className={inputClass()}
                  disabled={editor.capabilityDefaultScope !== "session"}
                />
              </div>
            </div>
          </div>

          {!isWebModelRuntime(editor.runtime) && (
            <div className={settingsWorkspaceSectionClass}>
              <div className="text-sm font-semibold text-[var(--color-text-primary)]">
                {t("actorProfiles.env")}
              </div>
              <div className="text-xs mt-1 text-[var(--color-text-muted)]">
                {t("actorProfiles.envHint")}
              </div>
              {duplicateSourceProfileId ? (
                <div className="text-xs mt-1 text-[var(--color-text-tertiary)]">
                  {t("actorProfiles.duplicateSecretsHint", { source: duplicateSourceLabel })}
                </div>
              ) : null}
              {secretKeys.length ? (
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {secretKeys.map((key) => (
                    <span
                      key={key}
                      title={secretMasks[key] ? `${key}=${secretMasks[key]}` : key}
                      className="px-2 py-0.5 rounded text-xs bg-[var(--color-bg-secondary)] text-[var(--color-text-secondary)]"
                    >
                      {key}
                    </span>
                  ))}
                </div>
              ) : (
                <div className="mt-2 text-xs text-[var(--color-text-muted)]">
                  {t("actorProfiles.noSecrets")}
                </div>
              )}

              <div className="mt-3">
                <label className={labelClass()}>{t("actorProfiles.setSecrets")}</label>
                <textarea
                  value={secretSetText}
                  onChange={(e) => setSecretSetText(e.target.value)}
                  className={`${inputClass()} min-h-[90px] font-mono`}
                  placeholder={t("actorProfiles.setSecretsPlaceholder")}
                />
              </div>
              <div className="mt-3">
                <label className={labelClass()}>{t("actorProfiles.unsetSecrets")}</label>
                <textarea
                  value={secretUnsetText}
                  onChange={(e) => setSecretUnsetText(e.target.value)}
                  className={`${inputClass()} min-h-[70px] font-mono`}
                  placeholder={t("actorProfiles.unsetSecretsPlaceholder")}
                />
              </div>
              <label className="mt-3 inline-flex items-center gap-2 text-sm text-[var(--color-text-secondary)]">
                <input
                  type="checkbox"
                  checked={secretClear}
                  onChange={(e) => setSecretClear(e.target.checked)}
                />
                {t("actorProfiles.clearSecrets")}
              </label>
            </div>
          )}
        </div>
        <div className={settingsDialogFooterClass}>
          <button type="button" onClick={closeEditor} className={secondaryButtonClass()}>
            {t("common:cancel")}
          </button>
          <button
            type="button"
            onClick={() => void handleSave()}
            disabled={editorBusy}
            className={primaryButtonClass(editorBusy)}
          >
            {editorBusy ? t("common:saving") : t("common:save")}
          </button>
        </div>
      </div>
    </div>
  ) : null;

  const loadProfiles = async () => {
    const visit = ++listVisit.current;
    const isCurrent = () => listVisit.current === visit;
    setBusy(true);
    setErr("");
    try {
      const session = await ensureSessionContext(isCurrent);
      if (!isCurrent()) return;
      if (isMyScope && !(session?.signedIn && session.userId)) {
        setProfiles(null);
        setErr(t("actorProfiles.myProfilesLoginRequired"));
        return;
      }
      const resp = await api.listProfiles(isMyScope ? "my" : "global");
      if (!isCurrent()) return;
      if (resp.ok) {
        setProfiles(Array.isArray(resp.result?.profiles) ? resp.result.profiles : []);
      } else {
        setErr(
          scopeRequestError(resp.error?.code, resp.error?.message || t("actorProfiles.loadFailed")),
        );
      }
    } catch (e) {
      if (isCurrent()) {
        console.error("Failed to load actor profiles:", e);
        setErr(t("actorProfiles.loadFailed"));
      }
    } finally {
      if (isCurrent()) setBusy(false);
    }
  };

  const refreshAllGroupsActors = async () => {
    await refreshGroups();
    const latestGroups = useGroupStore.getState().groups;
    const ids = Array.from(
      new Set(
        (Array.isArray(latestGroups) ? latestGroups : groups)
          .map((item) => String(item?.group_id || "").trim())
          .filter((id) => id.length > 0),
      ),
    );
    await Promise.all(
      ids.map(async (gid) => {
        try {
          await refreshActors(gid);
        } catch (e) {
          console.error(`Failed to refresh actors for group=${gid}:`, e);
        }
      }),
    );
  };

  const loadProfileSecrets = async (profileId: string, visit: number, runtime: string) => {
    if (!profileId || isWebModelRuntime(runtime)) {
      setSecretKeys([]);
      setSecretMasks({});
      return;
    }
    if (isMyScope && !profileLookup.ownerId) {
      setSecretKeys([]);
      setSecretMasks({});
      return;
    }
    const resp = await api.fetchProfilePrivateEnvKeys(profileId, profileLookup);
    if (visit !== editorVisit.current) return;
    if (!resp.ok) {
      setEditorErr(resp.error?.message || t("actorProfiles.loadSecretsFailed"));
      setSecretKeys([]);
      setSecretMasks({});
      return;
    }
    const keys = Array.isArray(resp.result?.keys) ? resp.result.keys : [];
    const masked =
      resp.result?.masked_values && typeof resp.result.masked_values === "object"
        ? resp.result.masked_values
        : {};
    setSecretKeys(keys);
    setSecretMasks(masked);
  };

  const listContextRef = useRef({ scope });
  useEffect(() => {
    const scopeChanged = listContextRef.current.scope !== scope;
    listContextRef.current = { scope };
    if (scopeChanged) {
      listVisit.current += 1;
      usageVisit.current += 1;
      setProfiles(null);
      setErr("");
      setBusy(false);
      setUsageBusyProfileId("");
      setSessionUserId("");
      if (!editorOnly) {
        editorVisit.current += 1;
        setEditorBusy(false);
        setEditorErr("");
        setSecretKeys([]);
        setSecretMasks({});
        setDuplicateSourceProfileId("");
        setEditorOpen(false);
      }
    }
    if (isActive && !editorOnly) {
      void loadProfiles();
    }
    return () => {
      listContextRef.current = { scope };
      listVisit.current += 1;
      usageVisit.current += 1;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isActive, editorOnly, scope]);

  // Every opening, including one that replaces an open editor, starts from a fresh
  // state and takes that state as the baseline in the same update.
  const beginEditor = (next: EditorState, duplicateSourceId = "") => {
    setEditorBusy(false);
    setEditor(next);
    setEditorBaseline(JSON.stringify(next));
    setSecretKeys([]);
    setSecretMasks({});
    setSecretSetText("");
    setSecretUnsetText("");
    setSecretClear(false);
    setDuplicateSourceProfileId(duplicateSourceId);
    setEditorErr("");
    setEditorOpen(true);
  };

  const openNew = (defaultName = "") => {
    editorVisit.current += 1;
    beginEditor({ ...buildEditor(), name: defaultName });
  };

  const openEdit = async (profile: ActorProfile) => {
    const visit = ++editorVisit.current;
    beginEditor(buildEditor(profile));
    await loadProfileSecrets(String(profile.id || ""), visit, String(profile.runtime || ""));
  };

  const openDuplicate = async (profile: ActorProfile) => {
    const visit = ++editorVisit.current;
    const sourceId = String(profile.id || "").trim();
    beginEditor(
      {
        ...buildEditor(profile),
        id: "",
        revision: 0,
        name: `${String(profile.name || "").trim()} Copy`.trim(),
      },
      sourceId,
    );
    await loadProfileSecrets(sourceId, visit, String(profile.runtime || ""));
  };

  const handleDelete = async (profile: ActorProfile) => {
    if (!window.confirm(t("actorProfiles.deleteConfirm", { name: profile.name || profile.id })))
      return;
    const ownerId = isMyScope ? sessionUserId.trim() : "";
    if (isMyScope && !ownerId) {
      setErr(t("actorProfiles.myProfilesLoginRequired"));
      return;
    }
    const context = listContextRef.current;
    const isCurrent = () => listContextRef.current === context;
    setErr("");
    try {
      const resp = await api.deleteProfile(String(profile.id || ""), {
        scope: profileScope,
        ownerId,
      });
      if (!isCurrent()) return;
      if (!resp.ok) {
        const code = String(resp.error?.code || "").trim();
        // Chet has no custom fallback to convert to, so the user switches it first.
        if (code === "profile_in_use_by_chet") {
          setErr(t("actorProfiles.deleteInUseByChet"));
          return;
        }
        if (code === "profile_in_use") {
          const details = resp.error?.details as { usage?: ActorProfileUsage[] } | undefined;
          const usage = Array.isArray(details?.usage) ? details.usage : [];
          const lines = usage
            .slice(0, 6)
            .map((item) => {
              if (item.consumer === "voice_secretary") return t("voiceSettings.profileUsage");
              if (item.consumer === "chet") return t("actorProfiles.chetUsage");
              const gid = String(item.group_id || "").trim();
              const aid = String(item.actor_id || "").trim();
              if (!gid || !aid) return "";
              const gtitle = String(item.group_title || "").trim();
              const atitle = String(item.actor_title || "").trim();
              const groupLabel = gtitle ? `${gtitle} (${gid})` : gid;
              const actorLabel = atitle ? `${atitle} (${aid})` : aid;
              return `${t("actorProfiles.deleteInUseEntryGroup", { group: groupLabel })}\n  ${t("actorProfiles.deleteInUseEntryActor", { actor: actorLabel })}`;
            })
            .filter((line) => line.length > 0)
            .join("\n");
          const over =
            usage.length > 6
              ? `\n${t("actorProfiles.deleteInUseMore", { count: usage.length - 6 })}`
              : "";
          const withUsage = lines ? `\n\n${lines}${over}` : "";
          const forceConfirm = window.confirm(
            `${t("actorProfiles.deleteInUseConfirm", { count: usage.length || Number(profile.usage_count || 0) })}${withUsage}\n\n${t(
              "actorProfiles.deleteInUseForce",
            )}`,
          );
          if (!forceConfirm || !isCurrent()) return;
          const forceResp = await api.deleteProfile(String(profile.id || ""), {
            scope: profileScope,
            ownerId,
            forceDetach: true,
          });
          if (!forceResp.ok) {
            if (isCurrent()) {
              setErr(
                forceResp.error?.code === "profile_in_use_by_chet"
                  ? t("actorProfiles.deleteInUseByChet")
                  : scopeRequestError(
                      forceResp.error?.code,
                      forceResp.error?.message || t("actorProfiles.deleteFailed"),
                    ),
              );
            }
            return;
          }
          // Detachment changes shared Actor state even after this page has closed.
          if (isCurrent()) await loadProfiles();
          await refreshAllGroupsActors();
          return;
        }
        setErr(
          scopeRequestError(
            resp.error?.code,
            resp.error?.message || t("actorProfiles.deleteFailed"),
          ),
        );
        return;
      }
      await loadProfiles();
    } catch (e) {
      if (isCurrent()) {
        console.error(`Failed to delete actor profile id=${String(profile.id || "")}:`, e);
        setErr(t("actorProfiles.deleteFailed"));
      }
    }
  };

  const handleShowUsage = async (profile: ActorProfile) => {
    const profileId = String(profile.id || "").trim();
    if (!profileId) return;
    const usageSeq = ++usageVisit.current;
    const isCurrent = () => usageVisit.current === usageSeq;
    setUsageBusyProfileId(profileId);
    setErr("");
    try {
      const resp = await api.getProfile(profileId, {
        scope: profileScope,
        ownerId: isMyScope ? sessionUserId.trim() : "",
      });
      if (!isCurrent()) return;
      if (!resp.ok) {
        setErr(
          scopeRequestError(
            resp.error?.code,
            resp.error?.message || t("actorProfiles.usageLoadFailed"),
          ),
        );
        return;
      }
      const usage = Array.isArray(resp.result?.usage) ? resp.result.usage : [];
      if (!usage.length) {
        window.alert(t("actorProfiles.usageEmpty"));
        return;
      }
      const title = t("actorProfiles.usageDialogTitle", {
        name: profile.name || profile.id || profileId,
      });
      const lines = usage
        .map((item) => {
          if (item.consumer === "voice_secretary") return t("voiceSettings.profileUsage");
          if (item.consumer === "chet") return t("actorProfiles.chetUsage");
          const gid = String(item.group_id || "").trim();
          const aid = String(item.actor_id || "").trim();
          if (!gid || !aid) return "";
          const gtitle = String(item.group_title || "").trim();
          const atitle = String(item.actor_title || "").trim();
          const groupLabel = gtitle ? `${gtitle} (${gid})` : gid;
          const actorLabel = atitle ? `${atitle} (${aid})` : aid;
          return `${t("actorProfiles.deleteInUseEntryGroup", { group: groupLabel })}\n${t("actorProfiles.deleteInUseEntryActor", { actor: actorLabel })}`;
        })
        .filter((line) => line.length > 0)
        .join("\n\n");
      window.alert(lines ? `${title}\n\n${lines}` : `${title}\n\n${t("actorProfiles.usageEmpty")}`);
    } catch (e) {
      if (isCurrent()) {
        console.error(`Failed to load usage for actor profile id=${profileId}:`, e);
        setErr(t("actorProfiles.usageLoadFailed"));
      }
    } finally {
      if (isCurrent()) setUsageBusyProfileId("");
    }
  };

  const handleSave = async () => {
    const name = editor.name.trim();
    if (!name) {
      setEditorErr(t("actorProfiles.nameRequired"));
      return;
    }
    const ownerId = isMyScope ? sessionUserId.trim() : "";
    if (isMyScope && !ownerId) {
      setEditorErr(t("actorProfiles.myProfilesLoginRequired"));
      return;
    }
    const visit = editorVisit.current;
    const isCurrentEditor = () => editorVisit.current === visit;
    setEditorBusy(true);
    setEditorErr("");
    try {
      const setParsed = parsePrivateEnvSetText(
        isWebModelRuntime(editor.runtime) ? "" : secretSetText,
      );
      if (!setParsed.ok) {
        setEditorErr(setParsed.error);
        return;
      }
      const unsetParsed = parsePrivateEnvUnsetText(
        isWebModelRuntime(editor.runtime) ? "" : secretUnsetText,
      );
      if (!unsetParsed.ok) {
        setEditorErr(unsetParsed.error);
        return;
      }

      const payload: Record<string, unknown> = {
        id: editor.id || undefined,
        name,
        scope: profileScope,
        owner_id: ownerId,
        runtime: editor.runtime,
        ...(supportsAcpMode(editor.runtime) ? { runtime_mode: editor.runtimeMode } : {}),
        command:
          isWebModelRuntime(editor.runtime) ||
          (editorSupportsDefaultCommand && editor.useDefaultCommand)
            ? ""
            : editor.command.trim(),
        submit: editor.submit,
        env: {},
        capability_defaults: {
          autoload_capabilities: parseCapabilityIdInput(editor.capabilityAutoloadText),
          default_scope: editor.capabilityDefaultScope,
          session_ttl_seconds: Math.max(60, Math.trunc(editor.capabilitySessionTtlSeconds || 3600)),
        },
      };
      if (
        !isWebModelRuntime(editor.runtime) &&
        editorSupportsDefaultCommand &&
        !editor.useDefaultCommand &&
        !String(payload.command || "").trim()
      ) {
        setEditorErr(t("actorProfiles.commandOverrideRequired"));
        return;
      }
      if (
        String(editor.runtime || "").trim() === "custom" &&
        !String(payload.command || "").trim()
      ) {
        setEditorErr(t("actorProfiles.customRuntimeCommandRequired"));
        return;
      }
      const copyFromProfileId = isWebModelRuntime(editor.runtime)
        ? ""
        : duplicateSourceProfileId.trim();
      const hasSecretOps =
        !isWebModelRuntime(editor.runtime) &&
        (secretClear ||
          Object.keys(setParsed.setVars).length > 0 ||
          unsetParsed.unsetKeys.length > 0);
      const expectedRevision = editor.id ? editor.revision : undefined;
      const upsertResp = await api.saveProfile(payload, expectedRevision);
      if (!upsertResp.ok) {
        if (isCurrentEditor()) {
          setEditorErr(
            scopeRequestError(
              upsertResp.error?.code,
              upsertResp.error?.message || t("actorProfiles.saveFailed"),
            ),
          );
        }
        return;
      }
      const profile = upsertResp.result?.profile;
      const profileId = String(profile?.id || "").trim();
      if (!profile || !profileId) {
        if (isCurrentEditor()) setEditorErr(t("actorProfiles.saveFailed"));
        return;
      }
      // A stopped DeepSeek member shows the manual-start hint only while its profile also selects
      // DeepSeek: read the member list again once the saved runtime can have changed it.
      const { selectedGroupId, actors } = useGroupStore.getState();
      if (
        selectedGroupId &&
        actors.some(
          (actor) =>
            actor.runtime === "deepseek" &&
            !actor.running &&
            actorProfileMatchesRef(profile, {
              profileId: actor.profile_id,
              profileScope: actor.profile_scope,
              profileOwner: actor.profile_owner,
            }),
        )
      ) {
        void refreshActors(selectedGroupId);
      }

      // Configuration is committed even if a subsequent secret operation fails.
      // Keep the draft, but retry against this exact Profile and revision.
      if (isCurrentEditor()) {
        setEditor((current) => ({
          ...current,
          id: profileId,
          revision: Number(profile?.revision || 0),
        }));
      }

      // Finish the submitted writes for this Profile even if its editor has departed.
      if (copyFromProfileId && copyFromProfileId !== profileId) {
        const copyResp = await api.copyProfilePrivateEnvFromProfile(
          profileId,
          copyFromProfileId,
          profileLookup,
        );
        if (!copyResp.ok) {
          if (isCurrentEditor()) {
            setEditorErr(copyResp.error?.message || t("actorProfiles.saveSecretsFailed"));
          }
          return;
        }
      }

      if (copyFromProfileId && isCurrentEditor()) setDuplicateSourceProfileId("");
      if (hasSecretOps) {
        const secretResp = await api.updateProfilePrivateEnv(
          profileId,
          setParsed.setVars,
          unsetParsed.unsetKeys,
          secretClear,
          profileLookup,
        );
        if (!secretResp.ok) {
          if (isCurrentEditor()) {
            setEditorErr(secretResp.error?.message || t("actorProfiles.saveSecretsFailed"));
          }
          return;
        }
      }
      if (!isCurrentEditor()) return;
      if (!editorOnly) {
        await loadProfiles();
      }
      if (!isCurrentEditor()) return;
      setDuplicateSourceProfileId("");
      editorVisit.current += 1;
      setEditorBusy(false);
      setEditorOpen(false);
      onSaved?.(profile);
    } catch {
      if (isCurrentEditor()) setEditorErr(t("actorProfiles.saveFailed"));
    } finally {
      if (isCurrentEditor()) setEditorBusy(false);
    }
  };

  useEffect(() => {
    if (!editorRequest) return;
    if (editorRequest.profile) void openEdit(editorRequest.profile);
    else openNew(editorRequest.defaultName || "");
    // The request is a user action, not a response to form state changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editorRequest]);
  if (editorOnly) return editorModal ? <BodyPortal>{editorModal}</BodyPortal> : null;

  const hasProfiles = (profiles?.length ?? 0) > 0;
  const isEmptyLibrary = profiles?.length === 0 && !busy && !err;
  const noSearchResults = hasProfiles && filtered.length === 0 && !busy && !err;
  const newProfile = (
    <button type="button" className={primaryButtonClass(false)} onClick={() => openNew()}>
      {t("actorProfiles.newProfile")}
    </button>
  );

  return (
    <div className="space-y-5">
      <section className={settingsWorkspaceShellClass(isDark)}>
        <div className={settingsWorkspaceHeaderClass(isDark)}>
          <div>
            <h3
              className="text-sm font-semibold text-[var(--color-text-primary)]"
              data-settings-page-title
            >
              {isMyScope ? t("settings:tabs.myProfiles") : t("settings:tabs.actorProfiles")}
            </h3>
            {!isEmptyLibrary ? (
              <p className="mt-1 text-xs text-[var(--color-text-muted)]">
                {isMyScope
                  ? t("actorProfiles.myProfilesLoginRequired")
                  : t("actorProfiles.description")}
              </p>
            ) : null}
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {!isEmptyLibrary ? newProfile : null}
            <button
              className={secondaryButtonClass("sm")}
              onClick={() => void loadProfiles()}
              disabled={busy}
            >
              {busy ? t("common:loading") : t("actorProfiles.refresh")}
            </button>
          </div>
        </div>

        <div className={settingsWorkspaceBodyClass}>
          {err ? (
            <SettingsNotice tone="error" role={null} className="break-words">
              {err}
            </SettingsNotice>
          ) : null}

          {hasProfiles ? (
            <div className="grid min-w-0 gap-3 lg:grid-cols-[minmax(0,320px)_1fr] lg:items-end">
              <div>
                <label className={labelClass()}>{t("common:search")}</label>
                <input
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={t("actorProfiles.searchPlaceholder")}
                  className={inputClass()}
                />
              </div>
              <div className="text-xs leading-6 text-[var(--color-text-muted)] lg:text-right">
                {busy
                  ? t("common:loading")
                  : t("actorProfiles.usageCount", { count: filtered.length })}
              </div>
            </div>
          ) : null}

          <div className="space-y-3">
            {filtered.map((profile) => (
              <div key={profile.id} className={settingsWorkspacePanelClass(isDark)}>
                <div className="flex flex-col gap-3 xl:flex-row xl:items-start xl:justify-between">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <div className="truncate text-sm font-semibold text-[var(--color-text-primary)]">
                        {profile.name || profile.id}
                      </div>
                      <span
                        className={`inline-flex rounded-full border px-2 py-0.5 text-xs ${
                          isDark
                            ? "border-white/10 bg-white/[0.04] text-[var(--color-text-secondary)]"
                            : "border-black/8 bg-black/[0.03] text-[var(--color-text-secondary)]"
                        }`}
                      >
                        {runtimeProfileRuntimeLabel(profile)}
                      </span>
                    </div>
                    <div className="mt-1 text-xs text-[var(--color-text-tertiary)]">
                      <code>{profile.id}</code>
                    </div>
                    <div className="mt-3 flex flex-wrap gap-2">
                      <div className="text-xs text-[var(--color-text-muted)]">
                        {t("actorProfiles.usageCount", { count: Number(profile.usage_count || 0) })}
                      </div>
                      <div className="text-xs text-[var(--color-text-muted)]">
                        {t("actorProfiles.revision", { revision: Number(profile.revision || 0) })}
                      </div>
                    </div>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <button
                      onClick={() => void openEdit(profile)}
                      className={secondaryButtonClass("sm")}
                    >
                      {t("common:edit")}
                    </button>
                    <button
                      onClick={() => void openDuplicate(profile)}
                      className={secondaryButtonClass("sm")}
                    >
                      {t("actorProfiles.duplicate")}
                    </button>
                    <button
                      onClick={() => void handleShowUsage(profile)}
                      disabled={usageBusyProfileId === String(profile.id || "")}
                      className={secondaryButtonClass("sm")}
                    >
                      {usageBusyProfileId === String(profile.id || "")
                        ? t("common:loading")
                        : t("actorProfiles.viewUsage")}
                    </button>
                    <button
                      onClick={() => void handleDelete(profile)}
                      className={dangerButtonClass("sm")}
                      data-status-tone="error"
                    >
                      {t("common:delete")}
                    </button>
                  </div>
                </div>
              </div>
            ))}
            {isEmptyLibrary ? (
              <div>
                <h4 className="text-base font-medium text-[var(--color-text-primary)]">
                  {t("actorProfiles.empty")}
                </h4>
                <p className="mt-1 text-sm text-[var(--color-text-muted)]">
                  {t("actorProfiles.description")}
                </p>
                <div className="mt-3">{newProfile}</div>
              </div>
            ) : noSearchResults ? (
              <p className="text-sm text-[var(--color-text-muted)]">{t("common:noResults")}</p>
            ) : null}
          </div>
        </div>
      </section>

      {editorModal ? <BodyPortal>{editorModal}</BodyPortal> : null}
    </div>
  );
}
