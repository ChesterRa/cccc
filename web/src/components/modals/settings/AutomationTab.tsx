// AutomationTab configures scheduled rules.
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import * as api from "../../../services/api";
import type {
  Actor,
  AutomationRule,
  AutomationRuleAction,
  AutomationRuleSet,
  AutomationRuleStatus,
  AutomationSnippetCatalog,
} from "../../../types";
import {
  Section,
  SparkIcon,
  actionKind,
  clampInt,
  defaultNotifyAction,
  isValidId,
  nowId,
} from "./automationUtils";
import { AutomationRuleEditor } from "./AutomationRuleEditor";
import { AutomationRuleList } from "./AutomationRuleList";
import { AutomationSnippetsPage } from "./AutomationSnippetsPage";
import { cardClass, dangerButtonClass, primaryButtonClass, secondaryButtonClass } from "./types";

interface AutomationTabProps {
  isDark: boolean;
  groupId?: string;
  groupState?: string;
  devActors: Actor[];
  onBeforeLeaveChange?: (guard: () => boolean) => void;
}

type PersistCopy = { failureMessage: string; versionConflictMessage: string };

function cloneRule(rule: AutomationRule): AutomationRule {
  return JSON.parse(JSON.stringify(rule)) as AutomationRule;
}

function createRuleDraft(seed?: Partial<AutomationRule>): AutomationRule {
  const id = String(seed?.id || nowId("rule")).trim();
  return {
    id,
    enabled: seed?.enabled ?? true,
    scope: seed?.scope ?? "group",
    owner_actor_id: seed?.owner_actor_id ?? null,
    to: seed?.to ?? ["@foreman"],
    trigger: seed?.trigger ?? { kind: "interval", every_seconds: 900 },
    action: seed?.action ?? defaultNotifyAction(),
  };
}

export function AutomationTab(props: AutomationTabProps) {
  const { isDark, onBeforeLeaveChange } = props;
  const { t } = useTranslation("settings");

  const [rulesBusy, setRulesBusy] = useState(false);
  const [rulesErr, setRulesErr] = useState("");
  const [ruleset, setRuleset] = useState<AutomationRuleSet | null>(null);
  // The rules as last loaded: `ruleset` doubles as the unsaved draft.
  const [savedRuleset, setSavedRuleset] = useState<AutomationRuleSet | null>(null);
  const [runNotice, setRunNotice] = useState<{
    ruleId: string;
    text: string;
    tone: "ok" | "warning";
  } | null>(null);
  const [snippetCatalog, setSnippetCatalog] = useState<AutomationSnippetCatalog>({
    built_in: {},
    built_in_overrides: {},
    custom: {},
  });
  const [rulesVersion, setRulesVersion] = useState<number | undefined>(undefined);
  const [status, setStatus] = useState<Record<string, AutomationRuleStatus>>({});
  // The daemon's clock when `status` was computed, so a due rule can be told apart.
  const [serverNow, setServerNow] = useState<string | undefined>(undefined);
  const [configPath, setConfigPath] = useState("");
  const [supportedVars, setSupportedVars] = useState<string[]>([]);

  const [snippetManagerOpen, setSnippetManagerOpen] = useState(false);
  const [newSnippetId, setNewSnippetId] = useState("");
  const [templateErr, setTemplateErr] = useState("");
  const [snippetDrafts, setSnippetDrafts] = useState<Record<string, string>>({});

  const [editingRuleDraft, setEditingRuleDraft] = useState<AutomationRule | null>(null);
  const [editingRuleSourceId, setEditingRuleSourceId] = useState<string | null>(null);
  const [editingRuleIsNew, setEditingRuleIsNew] = useState(false);
  const [editingOneShotMode, setEditingOneShotMode] = useState<"after" | "exact">("after");
  const [editingOneShotAfterMinutes, setEditingOneShotAfterMinutes] = useState(30);
  const ruleBaseline = useRef<AutomationRule | null>(null);
  const snippetBaseline = useRef<Record<string, string>>({});
  const listOpener = useRef<HTMLButtonElement | null>(null);
  const newRuleButton = useRef<HTMLButtonElement | null>(null);

  const [showCompletedRules, setShowCompletedRules] = useState(false);
  const groupVisit = useRef({ groupId: props.groupId, request: 0 });
  if (groupVisit.current.groupId !== props.groupId) {
    groupVisit.current = { groupId: props.groupId, request: 0 };
  }

  const listDirty = useMemo(
    () => ruleset !== null && JSON.stringify(ruleset) !== JSON.stringify(savedRuleset),
    [ruleset, savedRuleset],
  );
  const ruleDirty =
    editingRuleDraft !== null &&
    JSON.stringify(editingRuleDraft) !== JSON.stringify(ruleBaseline.current);
  const snippetsDirty =
    snippetManagerOpen &&
    (newSnippetId.trim() !== "" ||
      JSON.stringify(snippetDrafts) !== JSON.stringify(snippetBaseline.current));
  const confirmDiscard = useCallback(
    (dirty: boolean) => {
      if (!dirty) return true;
      if (rulesBusy) return false;
      return window.confirm(t("automation.discardChanges"));
    },
    [rulesBusy, t],
  );
  useEffect(() => {
    onBeforeLeaveChange?.(() => confirmDiscard(listDirty || ruleDirty || snippetsDirty));
    return () => onBeforeLeaveChange?.(() => true);
  }, [confirmDiscard, listDirty, onBeforeLeaveChange, ruleDirty, snippetsDirty]);

  const beginOperation = () => {
    const visit = groupVisit.current;
    const request = ++visit.request;
    setRulesBusy(true);
    setRulesErr("");
    return () => groupVisit.current === visit && visit.request === request;
  };

  const loadRules = async (operationIsCurrent?: () => boolean) => {
    if (!props.groupId) return;
    // A mutation's follow-up read belongs to that same operation, including its UI effects.
    const isCurrent = operationIsCurrent ?? beginOperation();
    try {
      const resp = await api.fetchAutomation(props.groupId);
      if (!isCurrent()) return;
      if (!resp.ok) {
        setRulesErr(resp.error?.message || t("automation.failedToLoad"));
        return;
      }
      setRuleset(resp.result.ruleset);
      setSavedRuleset(resp.result.ruleset);
      setSnippetCatalog(
        resp.result.snippet_catalog || { built_in: {}, built_in_overrides: {}, custom: {} },
      );
      setRulesVersion(typeof resp.result.version === "number" ? resp.result.version : undefined);
      setStatus(resp.result.status || {});
      setServerNow(resp.result.server_now);
      setConfigPath(String(resp.result.config_path || ""));
      setSupportedVars(
        Array.isArray(resp.result.supported_vars) ? resp.result.supported_vars.map(String) : [],
      );
    } catch {
      if (isCurrent()) setRulesErr(t("automation.failedToLoad"));
    } finally {
      if (isCurrent()) setRulesBusy(false);
    }
  };

  useEffect(() => {
    const visit = groupVisit.current;
    setRuleset(null);
    setSavedRuleset(null);
    setRunNotice(null);
    setSnippetCatalog({ built_in: {}, built_in_overrides: {}, custom: {} });
    setRulesVersion(undefined);
    setStatus({});
    setServerNow(undefined);
    setConfigPath("");
    setSupportedVars([]);
    setRulesErr("");
    setRulesBusy(false);
    setShowCompletedRules(false);
    setEditingRuleDraft(null);
    setEditingRuleSourceId(null);
    setEditingRuleIsNew(false);
    setEditingOneShotMode("after");
    setEditingOneShotAfterMinutes(30);
    setTemplateErr("");
    setNewSnippetId("");
    setSnippetManagerOpen(false);
    if (props.groupId) void loadRules();
    return () => {
      visit.request += 1;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- reload on group switch
  }, [props.groupId]);

  const draft: AutomationRuleSet = ruleset || { rules: [], snippets: {} };
  const builtinSnippetDefaults = useMemo(
    () => ({ ...(snippetCatalog.built_in || {}) }),
    [snippetCatalog.built_in],
  );
  const builtinOverrideIds = useMemo(
    () => new Set(Object.keys(snippetCatalog.built_in_overrides || {})),
    [snippetCatalog.built_in_overrides],
  );
  const snippetIds = useMemo(() => {
    const all = new Set<string>([
      ...Object.keys(builtinSnippetDefaults || {}),
      ...Object.keys(draft.snippets || {}),
    ]);
    const builtInIds = Array.from(all)
      .filter((id) => builtinSnippetDefaults[id] !== undefined)
      .sort();
    const customIds = Array.from(all)
      .filter((id) => builtinSnippetDefaults[id] === undefined)
      .sort();
    return [...builtInIds, ...customIds];
  }, [builtinSnippetDefaults, draft.snippets]);
  const snippetModalIds = useMemo(() => {
    const all = new Set<string>([
      ...Object.keys(builtinSnippetDefaults || {}),
      ...Object.keys(snippetDrafts || {}),
    ]);
    const builtInIds = Array.from(all)
      .filter((id) => builtinSnippetDefaults[id] !== undefined)
      .sort();
    const customIds = Array.from(all)
      .filter((id) => builtinSnippetDefaults[id] === undefined)
      .sort();
    return [...builtInIds, ...customIds];
  }, [builtinSnippetDefaults, snippetDrafts]);

  const actorTargetOptions = useMemo(() => {
    const out: Array<{ value: string; label: string }> = [
      { value: "@foreman", label: "@foreman" },
      { value: "@peers", label: "@peers" },
      { value: "@all", label: "@all" },
    ];
    for (const actor of props.devActors || []) {
      if (!actor || !actor.id || actor.id === "user") continue;
      out.push({ value: actor.id, label: actor.title ? `${actor.id} (${actor.title})` : actor.id });
    }
    return out;
  }, [props.devActors]);

  const completedRuleIds = useMemo(() => {
    return draft.rules
      .filter((rule) => {
        const rid = String(rule.id || "").trim();
        const st = status[rid] || {};
        return Boolean(rid) && Boolean(st.completed);
      })
      .map((rule) => String(rule.id || "").trim());
  }, [draft.rules, status]);

  const visibleRules = useMemo(() => {
    if (showCompletedRules) return draft.rules;
    return draft.rules.filter((rule) => {
      const rid = String(rule.id || "").trim();
      const st = status[rid] || {};
      return !st.completed;
    });
  }, [draft.rules, status, showCompletedRules]);

  const setDraft = (next: AutomationRuleSet) => setRuleset(next);

  const updateRule = (ruleId: string, patch: Partial<AutomationRule>) => {
    setDraft({
      ...draft,
      rules: draft.rules.map((rule) => (rule.id === ruleId ? { ...rule, ...patch } : rule)),
    });
  };

  const buildPersistedRuleset = (source: AutomationRuleSet): AutomationRuleSet => {
    const normalizedRules = source.rules.map((rule) => {
      if (!rule.action || rule.action.kind !== "notify") return rule;
      const notifyAction = rule.action as Extract<AutomationRuleAction, { kind: "notify" }>;
      const { kind: _kind, title: _unusedTitle, ...rest } = notifyAction;
      return { ...rule, action: { kind: "notify", ...rest } as AutomationRuleAction };
    });
    return { ...source, rules: normalizedRules };
  };

  const openRuleEditor = (
    rule: AutomationRule,
    options: { sourceId: string | null; isNew: boolean; opener: HTMLButtonElement },
  ) => {
    const initialRule = cloneRule(rule);
    ruleBaseline.current = initialRule;
    listOpener.current = options.opener;
    setEditingRuleDraft(initialRule);
    setEditingRuleSourceId(options.sourceId);
    setEditingRuleIsNew(options.isNew);
    setEditingOneShotMode(initialRule.trigger?.kind === "at" && !options.isNew ? "exact" : "after");
    setEditingOneShotAfterMinutes(30);
    setRulesErr("");
  };

  const openNewRule = (event: React.MouseEvent<HTMLButtonElement>) => {
    openRuleEditor(createRuleDraft(), { sourceId: null, isNew: true, opener: event.currentTarget });
  };

  const openExistingRule = (ruleId: string, opener: HTMLButtonElement) => {
    const rule = draft.rules.find((item) => String(item.id || "").trim() === ruleId);
    if (!rule) return;
    openRuleEditor(rule, { sourceId: ruleId, isNew: false, opener });
  };

  const closeRuleEditor = () => {
    setEditingRuleDraft(null);
    setEditingRuleSourceId(null);
    setEditingRuleIsNew(false);
    setEditingOneShotMode("after");
    setEditingOneShotAfterMinutes(30);
  };

  const refocusList = () => {
    requestAnimationFrame(() => {
      const opener = listOpener.current;
      (opener?.isConnected ? opener : newRuleButton.current)?.focus();
    });
  };

  const returnFromRule = () => {
    if (!confirmDiscard(ruleDirty)) return;
    closeRuleEditor();
    setRulesErr("");
    refocusList();
  };

  const setEditingOneShotModeValue = (mode: "after" | "exact") => {
    setEditingOneShotMode(mode);
    if (mode !== "after") return;
    setEditingRuleDraft((prev) =>
      prev
        ? {
            ...prev,
            trigger: {
              kind: "at",
              at: new Date(Date.now() + editingOneShotAfterMinutes * 60 * 1000).toISOString(),
            },
          }
        : prev,
    );
  };

  const setEditingOneShotAfterMinutesValue = (minutes: number) => {
    const nextMinutes = clampInt(minutes, 1, 7 * 24 * 60);
    setEditingOneShotAfterMinutes(nextMinutes);
    setEditingRuleDraft((prev) =>
      prev
        ? {
            ...prev,
            trigger: {
              kind: "at",
              at: new Date(Date.now() + nextMinutes * 60 * 1000).toISOString(),
            },
          }
        : prev,
    );
  };

  const openSnippetManager = (event: React.MouseEvent<HTMLButtonElement>) => {
    setTemplateErr("");
    setRulesErr("");
    setNewSnippetId("");
    const initialSnippets = { ...builtinSnippetDefaults, ...(draft.snippets || {}) };
    snippetBaseline.current = initialSnippets;
    listOpener.current = event.currentTarget;
    setSnippetDrafts(initialSnippets);
    setSnippetManagerOpen(true);
  };

  const closeSnippetManager = () => {
    setTemplateErr("");
    setNewSnippetId("");
    setSnippetManagerOpen(false);
  };

  const returnFromSnippets = () => {
    if (!confirmDiscard(snippetsDirty)) return;
    closeSnippetManager();
    setRulesErr("");
    refocusList();
  };

  const addSnippet = () => {
    const id = newSnippetId.trim();
    if (!id) {
      setTemplateErr(t("automation.validationSnippetNameRequired"));
      return;
    }
    if (!isValidId(id)) {
      setTemplateErr(t("automation.snippetInvalid"));
      return;
    }
    if (builtinSnippetDefaults[id] !== undefined) {
      setTemplateErr(t("automation.builtInSnippetReserved", { id }));
      return;
    }
    if (snippetDrafts[id] !== undefined) {
      setTemplateErr(t("automation.snippetExists", { id }));
      return;
    }
    setTemplateErr("");
    setNewSnippetId("");
    setSnippetDrafts((prev) => ({ ...prev, [id]: "" }));
  };

  const updateSnippet = (id: string, content: string) => {
    setSnippetDrafts((prev) => ({ ...prev, [id]: content }));
  };

  const deleteSnippet = (id: string) => {
    if (builtinSnippetDefaults[id] !== undefined) {
      return;
    }
    const ok = window.confirm(t("automation.deleteSnippetConfirm", { id }));
    if (!ok) return;
    setSnippetDrafts((prev) => {
      const next = { ...prev };
      delete next[id];
      return next;
    });
  };

  const resetBuiltinSnippet = (id: string) => {
    const fallback = builtinSnippetDefaults[id];
    if (fallback === undefined) return;
    setSnippetDrafts((prev) => ({ ...prev, [id]: fallback }));
  };

  const validateRuleset = (candidate: AutomationRuleSet): string | null => {
    const seen = new Set<string>();
    for (const rule of candidate.rules) {
      const id = String(rule.id || "").trim();
      if (!id) return t("automation.validationRuleNameRequired");
      if (!isValidId(id)) return t("automation.validationRuleNameInvalid", { id });
      if (seen.has(id)) return t("automation.validationRuleNameDuplicate", { id });
      seen.add(id);

      const triggerKind = String(rule.trigger?.kind || "interval");
      if (triggerKind === "interval") {
        const every = Number(
          rule.trigger && "every_seconds" in rule.trigger ? rule.trigger.every_seconds : 0,
        );
        if (!Number.isFinite(every) || every < 1)
          return t("automation.validationIntervalMin", { id });
      } else if (triggerKind === "cron") {
        const cronExpr = String(
          rule.trigger && "cron" in rule.trigger ? rule.trigger.cron : "",
        ).trim();
        if (!cronExpr) return t("automation.validationScheduleRequired", { id });
      } else if (triggerKind === "at") {
        const atRaw = String(rule.trigger && "at" in rule.trigger ? rule.trigger.at : "").trim();
        if (!atRaw) return t("automation.validationOneTimeRequired", { id });
        const atMillis = Date.parse(atRaw);
        if (!Number.isFinite(atMillis)) return t("automation.validationDateTimeInvalid", { id });
      } else {
        return t("automation.validationTriggerUnsupported", { id, kind: triggerKind });
      }
      if (rule.trigger && rule.trigger.kind !== "at" && rule.trigger.max_runs !== undefined) {
        const maxRuns = rule.trigger.max_runs;
        if (!Number.isSafeInteger(maxRuns) || maxRuns < 1)
          return t("automation.validationMaxRuns", { id });
      }

      const scope = String(rule.scope || "group");
      if (scope !== "group" && scope !== "personal")
        return t("automation.validationScopeInvalid", { id });
      if (scope === "personal" && !String(rule.owner_actor_id || "").trim()) {
        return t("automation.validationOwnerRequired", { id });
      }

      const recipients = Array.isArray(rule.to)
        ? rule.to.map((item) => String(item || "").trim()).filter(Boolean)
        : [];
      const kind = actionKind(rule.action);
      if (kind === "notify") {
        if (recipients.length === 0) return t("automation.validationRecipientRequired", { id });
        const snippetRef = String(
          rule.action && "snippet_ref" in rule.action ? rule.action.snippet_ref || "" : "",
        ).trim();
        const message = String(
          rule.action && "message" in rule.action ? rule.action.message || "" : "",
        ).trim();
        if (snippetRef && candidate.snippets[snippetRef] === undefined) {
          return t("automation.validationSnippetMissing", { id, snippet: snippetRef });
        }
        if (!snippetRef && !message) return t("automation.validationMessageRequired", { id });
      } else if (kind === "group_state") {
        if (triggerKind !== "at") return t("automation.validationGroupStateOneTimeOnly", { id });
        const targetState = String(
          rule.action && "state" in rule.action ? rule.action.state || "" : "",
        ).trim();
        if (!["active", "idle", "paused", "stopped"].includes(targetState)) {
          return t("automation.validationGroupStateTargetRequired", { id });
        }
      } else if (kind === "actor_control") {
        if (triggerKind !== "at") return t("automation.validationActorControlOneTimeOnly", { id });
        const operation = String(
          rule.action && "operation" in rule.action ? rule.action.operation || "" : "",
        ).trim();
        if (!["start", "stop", "restart"].includes(operation)) {
          return t("automation.validationActorControlOperationRequired", { id });
        }
        const targets = Array.isArray(
          rule.action && "targets" in rule.action ? rule.action.targets : [],
        )
          ? (rule.action as { targets?: string[] }).targets
              ?.map((item) => String(item || "").trim())
              .filter(Boolean) || []
          : [];
        if (targets.length === 0)
          return t("automation.validationActorControlTargetRequired", { id });
      }
    }

    for (const key of Object.keys(candidate.snippets || {})) {
      const id = String(key || "").trim();
      if (!id) return t("automation.validationSnippetNameRequired");
      if (!isValidId(id)) return t("automation.validationRuleNameInvalid", { id });
    }
    return null;
  };

  const persistRuleset = async (
    nextDraft: AutomationRuleSet,
    copy: PersistCopy,
  ): Promise<boolean> => {
    if (!props.groupId) return false;
    const err = validateRuleset(nextDraft);
    if (err) {
      setRulesErr(err);
      return false;
    }

    const isCurrent = beginOperation();
    try {
      const resp = await api.updateAutomation(
        props.groupId,
        buildPersistedRuleset(nextDraft),
        rulesVersion,
      );
      if (!isCurrent()) return false;
      if (!resp.ok) {
        const code = String(resp.error?.code || "").trim();
        if (code === "version_conflict") {
          await loadRules(isCurrent);
          if (isCurrent()) {
            setRulesErr(copy.versionConflictMessage);
          }
          return false;
        }
        setRulesErr(resp.error?.message || copy.failureMessage);
        return false;
      }
      await loadRules(isCurrent);
      return isCurrent();
    } catch {
      if (isCurrent()) setRulesErr(copy.failureMessage);
      return false;
    } finally {
      if (isCurrent()) setRulesBusy(false);
    }
  };

  const saveRules = async (): Promise<boolean> =>
    persistRuleset(draft, {
      failureMessage: t("automation.failedToSave"),
      versionConflictMessage: t("automation.versionConflict"),
    });

  const saveRuleEditor = async (): Promise<void> => {
    if (!editingRuleDraft) return;
    const nextRules = editingRuleSourceId
      ? draft.rules.map((rule) =>
          String(rule.id || "").trim() === editingRuleSourceId ? editingRuleDraft : rule,
        )
      : [...draft.rules, editingRuleDraft];
    const ok = await persistRuleset(
      { ...draft, rules: nextRules },
      {
        failureMessage: t("automation.failedToSave"),
        versionConflictMessage: t("automation.versionConflict"),
      },
    );
    if (ok) {
      closeRuleEditor();
      refocusList();
    }
  };

  const saveSnippetManager = async (): Promise<void> => {
    const ok = await persistRuleset(
      { ...draft, snippets: { ...builtinSnippetDefaults, ...snippetDrafts } },
      {
        failureMessage: t("automation.failedToSave"),
        versionConflictMessage: t("automation.versionConflict"),
      },
    );
    if (ok) {
      closeSnippetManager();
      refocusList();
    }
  };

  const removeRule = (ruleId: string) => {
    setDraft({ ...draft, rules: draft.rules.filter((rule) => rule.id !== ruleId) });
    if (editingRuleSourceId === ruleId) closeRuleEditor();
  };

  // Runs the saved rule once. Only the status is refreshed afterwards, so
  // unsaved edits elsewhere in the list stay; a run is never retried.
  const runRuleNow = async (ruleId: string) => {
    if (!props.groupId) return;
    const drafted = draft.rules.find((rule) => rule.id === ruleId);
    const saved = savedRuleset?.rules.find((rule) => rule.id === ruleId);
    if (!drafted || !saved || JSON.stringify(drafted) !== JSON.stringify(saved)) {
      setRunNotice({ ruleId, text: t("automation.runSaveFirst"), tone: "warning" });
      return;
    }
    const groupId = props.groupId;
    const isCurrent = beginOperation();
    setRunNotice(null);
    let notice: { text: string; tone: "ok" | "warning" };
    try {
      const resp = await api.runAutomationRule(groupId, ruleId, rulesVersion);
      if (!isCurrent()) return;
      if (resp.ok) {
        const recipients = resp.result.notified.join(", ");
        notice = { text: t("automation.runSent", { recipients }), tone: "ok" };
      } else {
        const code = String(resp.error?.code || "").trim();
        const known: Record<string, string> = {
          group_paused: "automation.runPaused",
          group_stopped: "automation.runStopped",
          no_notification: "automation.runNothingSent",
          version_conflict: "automation.runConflict",
        };
        notice = { text: t(known[code] || "automation.runUnknown"), tone: "warning" };
      }
    } catch {
      if (!isCurrent()) return;
      notice = { text: t("automation.runUnknown"), tone: "warning" };
    }
    setRunNotice({ ruleId, ...notice });
    try {
      const refreshed = await api.fetchAutomation(groupId);
      if (isCurrent() && refreshed.ok) {
        setStatus(refreshed.result.status || {});
        setServerNow(refreshed.result.server_now);
      }
    } catch {
      // The notice already says what is known; the status refreshes on reopen.
    } finally {
      if (isCurrent()) setRulesBusy(false);
    }
  };

  const clearCompletedRules = async () => {
    if (!props.groupId) return;
    if (completedRuleIds.length <= 0) {
      setRulesErr(t("automation.noCompletedToClear"));
      return;
    }
    const ok = window.confirm(
      t("automation.clearCompletedConfirm", { count: completedRuleIds.length }),
    );
    if (!ok) return;

    const removing = new Set(completedRuleIds);
    const nextDraft: AutomationRuleSet = {
      ...draft,
      rules: draft.rules.filter((rule) => !removing.has(String(rule.id || "").trim())),
    };

    const persisted = await persistRuleset(nextDraft, {
      failureMessage: t("automation.failedToClear"),
      versionConflictMessage: t("automation.versionConflictShort"),
    });
    if (persisted && editingRuleSourceId && removing.has(editingRuleSourceId)) {
      closeRuleEditor();
    }
  };

  const resetToBaseline = async () => {
    if (!props.groupId) return;
    const ok = window.confirm(t("automation.resetConfirm"));
    if (!ok) return;
    const isCurrent = beginOperation();
    try {
      const resp = await api.resetAutomationBaseline(props.groupId, rulesVersion);
      if (!isCurrent()) return;
      if (!resp.ok) {
        const code = String(resp.error?.code || "").trim();
        if (code === "version_conflict") {
          await loadRules(isCurrent);
          if (isCurrent()) {
            setRulesErr(t("automation.versionConflictShort"));
          }
          return;
        }
        setRulesErr(resp.error?.message || t("automation.failedToReset"));
        return;
      }
      closeRuleEditor();
      closeSnippetManager();
      await loadRules(isCurrent);
    } catch {
      if (isCurrent()) setRulesErr(t("automation.failedToReset"));
    } finally {
      if (isCurrent()) setRulesBusy(false);
    }
  };

  if (!props.groupId) {
    return (
      <div className={cardClass()}>
        <div className="text-sm text-[var(--color-text-secondary)]">
          {t("automation.openFromGroup")}
        </div>
      </div>
    );
  }

  const editingRuleStatus =
    editingRuleSourceId && status[editingRuleSourceId] ? status[editingRuleSourceId] : {};

  return (
    <>
      <div
        hidden={editingRuleDraft !== null || snippetManagerOpen}
        className="space-y-6 animate-in fade-in slide-in-from-bottom-2 duration-300"
      >
        <div>
          <h3
            className="text-sm font-medium text-[var(--color-text-secondary)]"
            data-settings-page-title
          >
            {t("automation.title")}
          </h3>
          <p className="text-xs mt-1 text-[var(--color-text-muted)]">
            {t("automation.description")}{" "}
            <span className="font-mono break-all">
              {configPath || t("automation.configPathFallback")}
            </span>
            .
          </p>
        </div>

        <Section
          isDark={isDark}
          icon={SparkIcon}
          title={t("automation.rulesTitle")}
          description={t("automation.rulesDescription")}
        >
          {rulesErr ? (
            <div className="text-xs text-rose-600 dark:text-rose-300" data-status-tone="error">
              {rulesErr}
            </div>
          ) : null}

          <div className="space-y-2">
            <div className="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-2">
              <div className="grid grid-cols-2 gap-2 sm:flex sm:items-center">
                <button
                  ref={newRuleButton}
                  type="button"
                  className={`${secondaryButtonClass()} w-full sm:w-auto sm:whitespace-nowrap`}
                  onClick={openNewRule}
                  disabled={rulesBusy}
                  title={t("automation.createRuleTitle")}
                >
                  {t("automation.newRule")}
                </button>
                <button
                  type="button"
                  className={`${secondaryButtonClass()} w-full sm:w-auto sm:whitespace-nowrap`}
                  onClick={openSnippetManager}
                  disabled={rulesBusy}
                  title={t("automation.manageSnippetsTitle")}
                >
                  {t("automation.snippets")}
                </button>
              </div>

              <div className="grid grid-cols-2 gap-2 sm:flex sm:items-center">
                <button
                  type="button"
                  className={`${dangerButtonClass()} w-full sm:w-auto sm:whitespace-nowrap`}
                  onClick={resetToBaseline}
                  disabled={rulesBusy}
                  title={t("automation.resetTitle")}
                >
                  {t("automation.resetToDefaults")}
                </button>
                <button
                  type="button"
                  className={`${primaryButtonClass(rulesBusy)} w-full sm:w-auto sm:whitespace-nowrap`}
                  onClick={() => void saveRules()}
                  disabled={rulesBusy}
                  title={t("automation.saveTitle")}
                >
                  {rulesBusy ? t("automation.saving") : t("common:save")}
                </button>
              </div>
            </div>
          </div>

          <AutomationRuleList
            isDark={isDark}
            groupState={props.groupState}
            visibleRules={visibleRules}
            status={status}
            serverNow={serverNow}
            rulesBusy={rulesBusy}
            showCompletedRules={showCompletedRules}
            completedRuleIds={completedRuleIds}
            onToggleShowCompleted={setShowCompletedRules}
            onClearCompleted={clearCompletedRules}
            onToggleRuleEnabled={(ruleId, enabled) => updateRule(ruleId, { enabled })}
            onEditRule={openExistingRule}
            onRunRule={(ruleId) => void runRuleNow(ruleId)}
            runNotice={runNotice}
            onDeleteRule={removeRule}
          />

          <div className="mt-2 text-xs text-[var(--color-text-muted)]">
            {t("automation.editHint")}
          </div>
        </Section>
      </div>

      {editingRuleDraft ? (
        <AutomationRuleEditor
          isDark={isDark}
          ruleDraft={editingRuleDraft}
          ruleStatus={editingRuleStatus}
          serverNow={serverNow}
          isNewRule={editingRuleIsNew}
          errorMessage={rulesErr}
          saveBusy={rulesBusy}
          snippetIds={snippetIds}
          snippets={{ ...builtinSnippetDefaults, ...(draft.snippets || {}) }}
          actorTargetOptions={actorTargetOptions}
          oneShotMode={editingOneShotMode}
          oneShotAfterMinutes={editingOneShotAfterMinutes}
          onRuleChange={setEditingRuleDraft}
          onClose={returnFromRule}
          onSetRulesErr={setRulesErr}
          onSetOneShotMode={setEditingOneShotModeValue}
          onSetOneShotAfterMinutes={setEditingOneShotAfterMinutesValue}
          onSave={saveRuleEditor}
        />
      ) : null}

      {snippetManagerOpen ? (
        <AutomationSnippetsPage
          isDark={isDark}
          templateErr={templateErr}
          saveErr={rulesErr}
          saveBusy={rulesBusy}
          newSnippetId={newSnippetId}
          supportedVars={supportedVars}
          snippetIds={snippetModalIds}
          snippets={snippetDrafts}
          builtinSnippetDefaults={builtinSnippetDefaults}
          builtinOverrideIds={Array.from(builtinOverrideIds)}
          onClose={returnFromSnippets}
          onNewSnippetIdChange={setNewSnippetId}
          onAddSnippet={addSnippet}
          onDeleteSnippet={deleteSnippet}
          onResetBuiltinSnippet={resetBuiltinSnippet}
          onUpdateSnippet={updateSnippet}
          onSave={saveSnippetManager}
        />
      ) : null}
    </>
  );
}
