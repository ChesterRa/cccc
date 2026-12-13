import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import * as api from "../../../services/api";
import { useCopyFeedback } from "../../../hooks/useCopyFeedback";
import { useModalA11y } from "../../../hooks/useModalA11y";
import type { Actor } from "../../../types";
import {
  buildHelpMarkdown,
  hasSectionBreak,
  parseHelpMarkdown,
  type HelpChangedBlock,
  type ParsedHelpMarkdown,
} from "../../../utils/helpMarkdown";
import { CopyIcon } from "../../Icons";
import { BodyPortal } from "../../ui/BodyPortal";
import { IconButton } from "../../ui/icon-button";
import { SegmentedChoice } from "../../ui/segmented-choice";
import {
  cardClass,
  inputClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsDialogPanelClass,
} from "./types";
import { SettingsCard, SettingsPage, SettingsRow } from "./SettingsKit";
import { useScrimEntry } from "../../ui/useScrimEntry";

type PromptKind = "preamble" | "help";
type PromptInfo = api.GroupPromptInfo;
type HelpViewMode = "structured" | "raw";
type HelpScopeId = "common" | "role:foreman" | "role:peer" | `actor:${string}`;

const EMPTY_HELP: ParsedHelpMarkdown = {
  common: "",
  foreman: "",
  peer: "",
  voiceSecretary: "",
  actorNotes: {},
  extraTaggedBlocks: [],
};

function displayActorName(actor: Actor): string {
  return String(actor.title || actor.id || "").trim() || String(actor.id || "").trim();
}

function uniqueChangedBlocks(blocks: HelpChangedBlock[]): HelpChangedBlock[] {
  const seen = new Set<string>();
  const out: HelpChangedBlock[] = [];
  for (const block of blocks) {
    const key = String(block || "").trim();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(block);
  }
  return out;
}

export function GuidanceTab({ isDark, groupId }: { isDark: boolean; groupId?: string }) {
  const { t } = useTranslation("settings");
  const copyWithFeedback = useCopyFeedback();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [hint, setHint] = useState("");
  const [prompts, setPrompts] = useState<Record<PromptKind, PromptInfo> | null>(null);
  // What the daemon last returned for each prompt: Save and Discard act only on a change.
  const [savedContent, setSavedContent] = useState<Record<PromptKind, string> | null>(null);
  const [actors, setActors] = useState<Actor[]>([]);
  const [expandedKind, setExpandedKind] = useState<PromptKind | null>(null);
  const expandedScrimRef = useScrimEntry<HTMLDivElement>(expandedKind !== null);
  const [helpViewMode, setHelpViewMode] = useState<HelpViewMode>("structured");
  const [helpStructured, setHelpStructured] = useState<ParsedHelpMarkdown>(EMPTY_HELP);
  const [helpTouchedRaw, setHelpTouchedRaw] = useState(false);
  const [helpChangedBlocks, setHelpChangedBlocks] = useState<HelpChangedBlock[]>([]);
  const [selectedHelpScope, setSelectedHelpScope] = useState<HelpScopeId>("common");
  const { modalRef: expandedModalRef } = useModalA11y(expandedKind !== null, () =>
    setExpandedKind(null),
  );
  const groupVisit = useRef({ groupId, request: 0 });
  if (groupVisit.current.groupId !== groupId) groupVisit.current = { groupId, request: 0 };

  const ids = { preamble: useId(), helpMode: useId(), helpEditor: useId(), helpAlert: useId() };
  // The expanded dialog renders a second copy of a card, so each copy needs its own ids
  // for labels to reach their own control.
  const idFor = (key: keyof typeof ids, expanded: boolean) =>
    expanded ? `${ids[key]}expanded` : ids[key];

  const liveDraft = useRef({ groupId, prompts });
  liveDraft.current = { groupId, prompts };

  const actorIds = useMemo(
    () => actors.map((actor) => String(actor.id || "").trim()).filter(Boolean),
    [actors],
  );
  const actorIdSet = useMemo(() => new Set(actorIds), [actorIds]);
  const orphanActorIds = useMemo(
    () =>
      Object.keys(helpStructured.actorNotes)
        .filter((actorId) => !actorIdSet.has(actorId))
        .sort(),
    [helpStructured.actorNotes, actorIdSet],
  );

  const syncHelpState = (content: string) => {
    setHelpStructured(parseHelpMarkdown(content));
  };

  const beginOperation = () => {
    const visit = groupVisit.current;
    const request = ++visit.request;
    setBusy(true);
    setErr("");
    setHint("");
    return () => groupVisit.current === visit && visit.request === request;
  };

  const load = async () => {
    if (!groupId) return;
    const isCurrent = beginOperation();
    try {
      const [promptsResp, actorsResp] = await Promise.all([
        api.fetchGroupPrompts(groupId),
        api.fetchActors(groupId, false),
      ]);
      if (!isCurrent()) return;
      if (!promptsResp.ok) {
        setErr(promptsResp.error?.message || t("guidance.failedToLoad"));
        setPrompts(null);
        setActors([]);
        return;
      }
      const p = promptsResp.result?.preamble;
      const h = promptsResp.result?.help;
      if (!p || !h) {
        setErr(t("guidance.invalidResponse"));
        setPrompts(null);
        setActors([]);
        return;
      }
      const nextActors = actorsResp.ok ? actorsResp.result?.actors || [] : [];
      setPrompts({ preamble: p, help: h });
      setSavedContent({ preamble: String(p.content || ""), help: String(h.content || "") });
      setActors(nextActors);
      syncHelpState(String(h.content || ""));
      setHelpTouchedRaw(false);
      setHelpChangedBlocks([]);
      setHelpViewMode("structured");
      setSelectedHelpScope("common");
    } catch {
      if (!isCurrent()) return;
      setErr(t("guidance.failedToLoad"));
      setPrompts(null);
      setActors([]);
    } finally {
      if (isCurrent()) setBusy(false);
    }
  };

  useEffect(() => {
    const visit = groupVisit.current;
    setPrompts(null);
    setSavedContent(null);
    setActors([]);
    setHelpStructured(EMPTY_HELP);
    setHelpTouchedRaw(false);
    setHelpChangedBlocks([]);
    setSelectedHelpScope("common");
    setExpandedKind(null);
    setErr("");
    setHint("");
    setBusy(false);
    if (groupId) void load();
    return () => {
      visit.request += 1;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- reload when group changes.
  }, [groupId]);

  const setPromptContent = (kind: PromptKind, content: string) => {
    setHint("");
    setPrompts((current) => {
      if (!current) return current;
      return { ...current, [kind]: { ...current[kind], content } };
    });
  };

  const setHelpContentRaw = (content: string) => {
    setPromptContent("help", content);
    setHelpStructured(parseHelpMarkdown(content));
    setHelpTouchedRaw(true);
    setHelpChangedBlocks([]);
  };

  const applyStructuredHelp = (next: ParsedHelpMarkdown, changed: HelpChangedBlock) => {
    const content = buildHelpMarkdown({
      common: next.common,
      foreman: next.foreman,
      peer: next.peer,
      voiceSecretary: next.voiceSecretary,
      actorNotes: next.actorNotes,
      actorOrder: actorIds,
      extraTaggedBlocks: next.extraTaggedBlocks,
    });
    setPromptContent("help", content);
    // Keep the live textarea state as typed. A build->parse roundtrip trims
    // trailing blank lines, which makes Enter feel broken in structured mode.
    setHelpStructured(next);
    setHelpChangedBlocks((current) => uniqueChangedBlocks([...current, changed]));
  };

  const updateCommon = (value: string) => {
    applyStructuredHelp({ ...helpStructured, common: value }, "common");
  };

  const updateRole = (role: "foreman" | "peer", value: string) => {
    if (role === "foreman") {
      applyStructuredHelp({ ...helpStructured, foreman: value }, "role:foreman");
      return;
    }
    applyStructuredHelp({ ...helpStructured, peer: value }, "role:peer");
  };

  const updateActorNote = (actorId: string, value: string) => {
    const nextActorNotes = { ...helpStructured.actorNotes, [actorId]: value };
    if (!String(value || "").trim()) delete nextActorNotes[actorId];
    applyStructuredHelp({ ...helpStructured, actorNotes: nextActorNotes }, `actor:${actorId}`);
  };

  const acceptSavedPrompt = (kind: PromptKind, saved: PromptInfo, submitted: string) => {
    if (liveDraft.current.groupId !== groupId) return;
    const editedWhileSaving = liveDraft.current.prompts?.[kind].content !== submitted;
    setSavedContent((current) =>
      current ? { ...current, [kind]: String(saved.content || "") } : current,
    );
    setPrompts((current) =>
      current
        ? {
            ...current,
            [kind]: {
              ...saved,
              content: editedWhileSaving ? current[kind].content : saved.content,
            },
          }
        : current,
    );
    if (kind === "help" && !editedWhileSaving) {
      syncHelpState(String(saved.content || ""));
      setHelpTouchedRaw(false);
      setHelpChangedBlocks([]);
    }
    if (!editedWhileSaving) setHint(t("saveFeedback.saved"));
  };

  const savePrompt = async (kind: PromptKind) => {
    if (!groupId || !prompts) return;
    const isCurrent = beginOperation();
    try {
      const resp = await api.updateGroupPrompt(groupId, kind, prompts[kind].content || "");
      if (!isCurrent()) return;
      if (!resp.ok) {
        setErr(resp.error?.message || t("guidance.failedToSave", { kind }));
        return;
      }
      acceptSavedPrompt(kind, resp.result, prompts[kind].content || "");
    } catch {
      if (isCurrent()) setErr(t("guidance.failedToSave", { kind }));
    } finally {
      if (isCurrent()) setBusy(false);
    }
  };

  const changeHelpViewMode = (mode: HelpViewMode) => {
    if (mode === "raw" && stopAtBrokenHelpScope()) return;
    setHelpViewMode(mode);
  };

  const saveHelp = async () => {
    if (!groupId || !prompts) return;
    if (stopAtBrokenHelpScope()) return;
    const isCurrent = beginOperation();
    try {
      const resp = await api.updateGroupPrompt(
        groupId,
        "help",
        prompts.help.content || "",
        helpTouchedRaw
          ? { editorMode: "raw" }
          : { editorMode: "structured", changedBlocks: helpChangedBlocks },
      );
      if (!isCurrent()) return;
      if (!resp.ok) {
        setErr(resp.error?.message || t("guidance.failedToSave", { kind: "help" }));
        return;
      }
      acceptSavedPrompt("help", resp.result, prompts.help.content || "");
    } catch {
      if (isCurrent()) setErr(t("guidance.failedToSave", { kind: "help" }));
    } finally {
      if (isCurrent()) setBusy(false);
    }
  };

  const focusPromptEditor = (button: HTMLButtonElement) => {
    if (document.activeElement === button) {
      button
        .closest("[data-settings-card]")
        ?.querySelector("textarea")
        ?.focus({ preventScroll: true });
    }
  };

  const resetPrompt = async (kind: PromptKind, button: HTMLButtonElement) => {
    if (!groupId || !prompts) return;
    const filename = prompts[kind]?.filename || kind;
    const ok = window.confirm(t("automation.resetGuidanceConfirm", { kind, filename }));
    if (!ok) return;
    focusPromptEditor(button);
    const isCurrent = beginOperation();
    try {
      const resp = await api.resetGroupPrompt(groupId, kind);
      if (!isCurrent()) return;
      if (!resp.ok) {
        setErr(resp.error?.message || t("guidance.failedToReset", { kind }));
        return;
      }
      acceptSavedPrompt(kind, resp.result, prompts[kind].content || "");
    } catch {
      if (isCurrent()) setErr(t("guidance.failedToReset", { kind }));
    } finally {
      if (isCurrent()) setBusy(false);
    }
  };

  if (!groupId) {
    return (
      <div className={cardClass(isDark)}>
        <div className="text-sm text-[var(--color-text-secondary)]">
          {t("guidance.openFromGroup")}
        </div>
      </div>
    );
  }

  const preamble = prompts?.preamble;
  const help = prompts?.help;
  const helpSource = help?.source || "builtin";
  const preambleSource = preamble?.source || "builtin";
  const editorClass = (expanded: boolean, minHeight: string) =>
    `${inputClass(isDark)} w-full font-mono text-xs leading-6 ${expanded ? "min-h-[60vh] resize-none" : `${minHeight} resize-y`}`;
  const captionClass = "text-[11px] font-medium text-[var(--color-text-muted)]";

  const renderSourceRow = (kind: PromptKind) => {
    const source = kind === "help" ? helpSource : preambleSource;
    const path = kind === "help" ? help?.path : preamble?.path;
    const nameStart = path ? Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1 : 0;
    return (
      <SettingsRow label={t("common:status")}>
        <span className="text-xs" data-guidance-source={source} data-status-label>
          {source === "home" ? t("guidance.overrideBadge") : t("guidance.builtinBadge")}
        </span>
        {path ? (
          <span className="flex min-w-0 flex-1 items-center gap-1 text-xs text-[var(--color-text-muted)]">
            <span className="flex min-w-0 font-mono" title={path}>
              {nameStart > 0 && (
                <span className="min-w-0 truncate">{path.slice(0, nameStart)}</span>
              )}
              <span className="min-w-0 max-w-full shrink-0 truncate">{path.slice(nameStart)}</span>
            </span>
            <IconButton
              type="button"
              variant="ghost"
              size="touch"
              label={t("common:copy")}
              onClick={() =>
                void copyWithFeedback(path, {
                  successMessage: t("common:copied"),
                  errorMessage: t("common:copyFailed"),
                })
              }
            >
              <CopyIcon size={14} />
            </IconButton>
          </span>
        ) : null}
      </SettingsRow>
    );
  };

  const promptDirty = (kind: PromptKind) =>
    Boolean(prompts && savedContent && (prompts[kind].content || "") !== savedContent[kind]);

  // Put back this prompt's saved text; the other prompt keeps its draft.
  const discardPrompt = (kind: PromptKind) => {
    if (!savedContent) return;
    if (kind === "help") {
      setPromptContent("help", savedContent.help);
      syncHelpState(savedContent.help);
      setHelpTouchedRaw(false);
      setHelpChangedBlocks([]);
      return;
    }
    setPromptContent(kind, savedContent[kind]);
  };

  const renderPromptActions = (kind: PromptKind, expanded: boolean) => {
    const source = kind === "help" ? helpSource : preambleSource;
    const dirty = promptDirty(kind);
    return (
      <>
        {!expanded ? (
          <button
            type="button"
            className={secondaryButtonClass("sm")}
            onClick={() => setExpandedKind(kind)}
            disabled={busy}
            title={t("guidance.expandTitle")}
          >
            <span>{t("guidance.expand")}</span>
          </button>
        ) : null}
        {source === "home" ? (
          <button
            type="button"
            className={secondaryButtonClass("sm")}
            onClick={(event) => void resetPrompt(kind, event.currentTarget)}
            disabled={busy}
            title={t("guidance.resetHint")}
          >
            {t("common:reset")}
          </button>
        ) : null}
        {dirty ? (
          <>
            <button
              type="button"
              className={secondaryButtonClass("sm")}
              onClick={(event) => {
                focusPromptEditor(event.currentTarget);
                discardPrompt(kind);
              }}
              disabled={busy}
            >
              {t("guidance.discardChanges")}
            </button>
            <button
              type="button"
              className={primaryButtonClass(busy)}
              onClick={(event) => {
                focusPromptEditor(event.currentTarget);
                if (kind === "help") void saveHelp();
                else void savePrompt(kind);
              }}
              disabled={busy}
            >
              {t("common:save")}
            </button>
          </>
        ) : null}
      </>
    );
  };

  const renderPreambleCard = (expanded = false) => (
    <SettingsCard
      title={t("guidance.preambleTitle")}
      description={t("guidance.preambleHint")}
      actions={renderPromptActions("preamble", expanded)}
    >
      {renderSourceRow("preamble")}
      <SettingsRow label={t("guidance.markdown")} htmlFor={idFor("preamble", expanded)} stacked>
        <textarea
          id={idFor("preamble", expanded)}
          className={editorClass(expanded, "min-h-[220px]")}
          value={preamble?.content || ""}
          onChange={(e) => setPromptContent("preamble", e.target.value)}
          spellCheck={false}
        />
      </SettingsRow>
    </SettingsCard>
  );

  const commonScope = {
    id: "common" as HelpScopeId,
    title: t("guidance.commonNotesTitle", "Common Notes"),
    hint: t("guidance.commonNotesHint", "Untagged help content shared by all agents."),
    placeholder: t(
      "guidance.commonNotesPlaceholder",
      "Keep shared guidance, workflow details, and appendices here...",
    ),
    value: helpStructured.common,
    roleLabel: undefined as string | undefined,
    isOrphan: false,
  };

  const foremanScope = {
    id: "role:foreman" as HelpScopeId,
    title: t("guidance.foremanNotesTitle", "Foreman Notes"),
    hint: t("guidance.foremanNotesHint", "Only foreman agents receive this scoped block."),
    placeholder: t(
      "guidance.foremanNotesPlaceholder",
      "Own outcome quality, review peer outputs, and keep shared direction coherent...",
    ),
    value: helpStructured.foreman,
    roleLabel: undefined as string | undefined,
    isOrphan: false,
  };

  const peerScope = {
    id: "role:peer" as HelpScopeId,
    title: t("guidance.peerNotesTitle", "Peer Notes"),
    hint: t("guidance.peerNotesHint", "Only peer agents receive this scoped block."),
    placeholder: t(
      "guidance.peerNotesPlaceholder",
      "Report risks early, deliver verifiable outputs, and say when the direction is wrong...",
    ),
    value: helpStructured.peer,
    roleLabel: undefined as string | undefined,
    isOrphan: false,
  };

  const actorScopes = actors.map((actor) => {
    const actorId = String(actor.id || "").trim();
    const note = String(helpStructured.actorNotes[actorId] || "");
    // Use the same role words as the member tabs.
    const role = String(actor.role || "").trim();
    const roleLabel = role
      ? t(role === "foreman" ? "actors:groupRoleForeman" : "actors:groupRolePeer")
      : t("guidance.unknownRole", "Unknown");
    return {
      id: `actor:${actorId}` as HelpScopeId,
      title: displayActorName(actor),
      hint: t(
        "guidance.actorNotesHint",
        "Local notes for specific agents. This is the same source edited from the agent modal shortcut.",
      ),
      placeholder: t(
        "guidance.actorNotePlaceholder",
        "Describe only this agent's local responsibilities, boundaries, and preferred behavior…",
      ),
      value: note,
      roleLabel,
      isOrphan: false,
    };
  });

  const orphanActorScopes = orphanActorIds.map((actorId) => {
    const note = String(helpStructured.actorNotes[actorId] || "");
    return {
      id: `actor:${actorId}` as HelpScopeId,
      title: actorId,
      hint: t(
        "guidance.actorNotesHint",
        "Local notes for specific agents. This is the same source edited from the agent modal shortcut.",
      ),
      placeholder: t(
        "guidance.orphanActorNotePlaceholder",
        "Keep or clean this leftover note for an agent that no longer exists…",
      ),
      value: note,
      roleLabel: t("guidance.orphanActorRole", "No longer in group"),
      isOrphan: true,
    };
  });

  const helpScopes = [commonScope, foremanScope, peerScope, ...actorScopes, ...orphanActorScopes];
  const selectedHelpScopeItem =
    helpScopes.find((item) => item.id === selectedHelpScope) || commonScope;

  // Raw edits reset the changed blocks. Check all scoped edits since then, even on another tab.
  const breaksScope = (item: (typeof helpScopes)[number]) =>
    item.id !== "common" && helpChangedBlocks.includes(item.id) && hasSectionBreak(item.value);

  const stopAtBrokenHelpScope = () => {
    const broken = helpScopes.find(breaksScope);
    if (!broken) return false;
    setSelectedHelpScope(broken.id);
    // The alert may be in another scope that renders only after the selection changes.
    const alertId = idFor("helpAlert", expandedKind === "help");
    requestAnimationFrame(() => {
      document.getElementById(alertId)?.scrollIntoView({ block: "nearest" });
    });
    return true;
  };

  const updateSelectedHelpScopeValue = (value: string) => {
    if (selectedHelpScopeItem.id === "common") {
      updateCommon(value);
      return;
    }
    if (selectedHelpScopeItem.id === "role:foreman") {
      updateRole("foreman", value);
      return;
    }
    if (selectedHelpScopeItem.id === "role:peer") {
      updateRole("peer", value);
      return;
    }
    updateActorNote(selectedHelpScopeItem.id.slice("actor:".length), value);
  };

  const scopeChoice = (caption: string, items: Array<{ id: HelpScopeId; title: string }>) => (
    <div className="flex min-w-0 flex-col items-start gap-1.5">
      <span className={captionClass}>{caption}</span>
      <SegmentedChoice
        kind="value"
        fill={false}
        ariaLabel={caption}
        value={selectedHelpScope}
        options={items.map((item) => ({ value: item.id, label: item.title }))}
        onChange={setSelectedHelpScope}
      />
    </div>
  );

  const renderHelpCard = (expanded = false) => (
    <SettingsCard
      title={t("guidance.helpTitle")}
      description={t("guidance.helpHint")}
      actions={renderPromptActions("help", expanded)}
    >
      {renderSourceRow("help")}
      <SettingsRow
        label={t("guidance.helpEditorTitle")}
        help={t(
          "guidance.helpEditorHint",
          "Structured mode edits common, role, and agent notes; raw mode keeps full-file control.",
        )}
        labelId={idFor("helpMode", expanded)}
      >
        <SegmentedChoice
          kind="value"
          fill={false}
          labelledBy={idFor("helpMode", expanded)}
          value={helpViewMode}
          options={[
            { value: "structured", label: t("guidance.structuredView", "Structured") },
            { value: "raw", label: t("guidance.rawView", "Raw Markdown") },
          ]}
          onChange={changeHelpViewMode}
        />
      </SettingsRow>
      {helpViewMode === "structured" ? (
        <SettingsRow
          label={t("guidance.editKind", { kind: selectedHelpScopeItem.title })}
          help={
            <>
              {selectedHelpScopeItem.hint}
              {selectedHelpScopeItem.roleLabel ? (
                <span className="ml-2 text-[10px]" data-status-label>
                  {selectedHelpScopeItem.roleLabel}
                </span>
              ) : null}
            </>
          }
          htmlFor={idFor("helpEditor", expanded)}
          stacked
        >
          <div className="flex w-full min-w-0 flex-col gap-3">
            {scopeChoice(t("guidance.commonAndRolesTitle", "Shared Scopes"), [
              commonScope,
              foremanScope,
              peerScope,
            ])}
            {actorScopes.length ? (
              scopeChoice(t("guidance.actorNotesTitle", "Agent Notes"), actorScopes)
            ) : (
              <div className="flex flex-col gap-1.5">
                <span className={captionClass}>{t("guidance.actorNotesTitle", "Agent Notes")}</span>
                <span className="text-xs text-[var(--color-text-muted)]">
                  {t(
                    "guidance.noActorsForStructuredHelp",
                    "No agents available in this group yet.",
                  )}
                </span>
              </div>
            )}
            {orphanActorScopes.length
              ? scopeChoice(
                  t("guidance.orphanActorNotesTitle", "Other agent notes"),
                  orphanActorScopes,
                )
              : null}
            {breaksScope(selectedHelpScopeItem) ? (
              <div
                id={idFor("helpAlert", expanded)}
                role="alert"
                className="scroll-mb-32 text-xs text-rose-600 dark:text-rose-400"
              >
                {t("actors:actorNotesSectionBreak")}
              </div>
            ) : null}
            <textarea
              id={idFor("helpEditor", expanded)}
              className={editorClass(expanded, "min-h-[320px]")}
              style={expanded ? undefined : { maxHeight: "44vh" }}
              value={selectedHelpScopeItem.value}
              onChange={(e) => updateSelectedHelpScopeValue(e.target.value)}
              placeholder={selectedHelpScopeItem.placeholder}
              spellCheck={false}
            />
          </div>
        </SettingsRow>
      ) : (
        <SettingsRow label={t("guidance.markdown")} htmlFor={idFor("helpEditor", expanded)} stacked>
          <textarea
            id={idFor("helpEditor", expanded)}
            className={editorClass(expanded, "min-h-[320px]")}
            style={expanded ? undefined : { maxHeight: "44vh" }}
            value={help?.content || ""}
            onChange={(e) => setHelpContentRaw(e.target.value)}
            spellCheck={false}
          />
        </SettingsRow>
      )}
    </SettingsCard>
  );

  return (
    <SettingsPage
      title={t("tabs.guidance")}
      description={
        <Trans
          i18nKey="guidance.overridesHint"
          ns="settings"
          components={[<span key="override" className="font-mono" />]}
        />
      }
    >
      {hint ? (
        <p role="status" className="text-sm text-[var(--color-accent-success)]">
          {hint}
        </p>
      ) : null}
      {err ? (
        <div
          role="alert"
          className="text-sm text-rose-600 dark:text-rose-400"
          data-status-tone="error"
        >
          {err}
        </div>
      ) : null}

      {renderPreambleCard()}
      {renderHelpCard()}

      {expandedKind ? (
        <BodyPortal>
          <div
            ref={expandedModalRef}
            key={expandedKind}
            className="fixed inset-0 z-[1000]"
            role="dialog"
            aria-modal="true"
            aria-label={t(
              expandedKind === "help" ? "guidance.helpTitle" : "guidance.preambleTitle",
            )}
          >
            {/* The prompt drafts live in this tab, so collapsing from the dark area keeps them. */}
            <div
              ref={expandedScrimRef}
              className="absolute inset-0 glass-overlay"
              onPointerDown={() => setExpandedKind(null)}
              aria-hidden="true"
            />
            <div className={settingsDialogPanelClass("xl")}>
              <div className="flex shrink-0 justify-end border-b border-[var(--glass-border-subtle)] px-3 py-2 sm:px-4 sm:py-3">
                <button
                  type="button"
                  className={secondaryButtonClass("sm")}
                  onClick={() => setExpandedKind(null)}
                >
                  {t("common:close")}
                </button>
              </div>
              <div className="@container/settings min-h-0 flex-1 overflow-y-auto p-4 sm:p-6 lg:p-7">
                {expandedKind === "help" ? renderHelpCard(true) : renderPreambleCard(true)}
              </div>
            </div>
          </div>
        </BodyPortal>
      ) : null}
    </SettingsPage>
  );
}
