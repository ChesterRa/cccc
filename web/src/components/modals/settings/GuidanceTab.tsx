import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import * as api from "../../../services/api";
import { useCopyFeedback } from "../../../hooks/useCopyFeedback";
import { useModalA11y } from "../../../hooks/useModalA11y";
import { useGroupStore } from "../../../stores/useGroupStore";
import { useModalStore } from "../../../stores/useModalStore";
import { useUIStore } from "../../../stores/useUIStore";
import { parseHelpMarkdown } from "../../../utils/helpMarkdown";
import { CopyIcon } from "../../Icons";
import { BodyPortal } from "../../ui/BodyPortal";
import { IconButton } from "../../ui/icon-button";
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

export function GuidanceTab({
  isDark,
  groupId,
  onBeforeLeaveChange,
}: {
  isDark: boolean;
  groupId?: string;
  onBeforeLeaveChange?: (guard: () => boolean) => void;
}) {
  const { t } = useTranslation(["settings", "actors", "modals"]);
  // The selected Group's members, whose settings these are.
  const actors = useGroupStore((state) => state.actors);
  const readOnly = useUIStore((state) => state.webReadOnly);
  const openContextPlace = useModalStore((state) => state.openContextPlace);
  const openActorEditor = useModalStore((state) => state.openActorEditor);
  const editedActorId = useModalStore((state) => state.editingActor?.id || "");
  const copyWithFeedback = useCopyFeedback();
  const [busy, setBusy] = useState(false);
  // Nothing may be typed over texts that are about to be replaced by the ones being read.
  const [reading, setReading] = useState(false);
  const [err, setErr] = useState("");
  const [hint, setHint] = useState("");
  const [prompts, setPrompts] = useState<Record<PromptKind, PromptInfo> | null>(null);
  // What the daemon last returned for each prompt: Save and Discard act only on a change.
  const [savedContent, setSavedContent] = useState<Record<PromptKind, string> | null>(null);
  const [expandedKind, setExpandedKind] = useState<PromptKind | null>(null);
  const expandedScrimRef = useScrimEntry<HTMLDivElement>(expandedKind !== null);
  const { modalRef: expandedModalRef } = useModalA11y(expandedKind !== null, () =>
    setExpandedKind(null),
  );
  const groupVisit = useRef({ groupId, request: 0 });
  if (groupVisit.current.groupId !== groupId) groupVisit.current = { groupId, request: 0 };

  const liveDraft = useRef({ groupId, prompts });
  liveDraft.current = { groupId, prompts };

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
    setReading(true);
    try {
      const promptsResp = await api.fetchGroupPrompts(groupId);
      if (!isCurrent()) return;
      if (!promptsResp.ok) {
        setErr(promptsResp.error?.message || t("guidance.failedToLoad"));
        setPrompts(null);
        return;
      }
      const p = promptsResp.result?.preamble;
      const h = promptsResp.result?.help;
      if (!p || !h) {
        setErr(t("guidance.invalidResponse"));
        setPrompts(null);
        return;
      }
      setPrompts({ preamble: p, help: h });
      setSavedContent({ preamble: String(p.content || ""), help: String(h.content || "") });
    } catch {
      if (!isCurrent()) return;
      setErr(t("guidance.failedToLoad"));
      setPrompts(null);
    } finally {
      if (isCurrent()) {
        setBusy(false);
        setReading(false);
      }
    }
  };

  useEffect(() => {
    const visit = groupVisit.current;
    setPrompts(null);
    setSavedContent(null);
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

  // An agent's text is edited in that agent's own dialog; read it again once that closes.
  const lastEditedId = useRef(editedActorId);
  useEffect(() => {
    const closed = !editedActorId && lastEditedId.current;
    lastEditedId.current = editedActorId;
    if (closed) void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when that dialog closes.
  }, [editedActorId]);

  const promptDirty = (kind: PromptKind) =>
    Boolean(prompts && savedContent && (prompts[kind].content || "") !== savedContent[kind]);
  const dirty = promptDirty("preamble") || promptDirty("help");
  const mayLeave = useCallback(
    () => !dirty || window.confirm(t("modals:context.unsavedAnyConfirm")),
    [dirty, t],
  );
  useEffect(() => {
    onBeforeLeaveChange?.(mayLeave);
    return () => onBeforeLeaveChange?.(() => true);
  }, [mayLeave, onBeforeLeaveChange]);

  const setPromptContent = (kind: PromptKind, content: string) => {
    setHint("");
    setPrompts((current) => {
      if (!current) return current;
      return { ...current, [kind]: { ...current[kind], content } };
    });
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
    if (!editedWhileSaving) setHint(t("saveFeedback.saved"));
  };

  const savePrompt = async (kind: PromptKind, button: HTMLButtonElement) => {
    if (!groupId || !prompts) return;
    // Saving an empty text deletes the file, so it asks the way Reset does.
    if (prompts[kind].source === "home" && !prompts[kind].content?.trim()) {
      return resetPrompt(kind, button);
    }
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
    const ok = window.confirm(
      [
        t("automation.resetGuidanceConfirm", { kind, filename }),
        ...(kind === "help" ? [t("guidance.resetRoles")] : []),
      ].join("\n\n"),
    );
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

  const editorClass = (expanded: boolean, minHeight: string) =>
    `${inputClass(isDark)} w-full font-mono text-xs leading-6 ${expanded ? "min-h-[60vh] resize-none" : `${minHeight} resize-y`}`;

  const renderSource = (kind: PromptKind) => {
    const source = prompts?.[kind].source || "builtin";
    const path = prompts?.[kind].path;
    const nameStart = path ? Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1 : 0;
    return (
      <div className="flex min-w-0 items-center gap-2 text-xs text-[var(--color-text-muted)]">
        <span data-guidance-source={source} data-status-label>
          {source === "home" ? t("guidance.overrideBadge") : t("guidance.builtinBadge")}
        </span>
        {path ? (
          <>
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
          </>
        ) : null}
      </div>
    );
  };

  const notes = parseHelpMarkdown(savedContent?.help || "").actorNotes;

  // Put back this prompt's saved text; the other prompt keeps its draft.
  const discardPrompt = (kind: PromptKind) => {
    if (!savedContent) return;
    setPromptContent(kind, savedContent[kind]);
  };

  // The three places are written elsewhere and read again here, which drops an unsaved text.
  const openPlace = (open: () => void) => {
    if (mayLeave()) open();
  };

  const renderPromptActions = (kind: PromptKind, expanded: boolean) => {
    const source = prompts?.[kind].source || "builtin";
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
                void savePrompt(kind, event.currentTarget);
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

  const renderCard = (kind: PromptKind, expanded = false) => (
    <SettingsCard
      title={t(`guidance.${kind}Title`)}
      description={t(`guidance.${kind}Hint`)}
      actions={renderPromptActions(kind, expanded)}
    >
      <textarea
        aria-label={t(`guidance.${kind}Title`)}
        className={editorClass(expanded, kind === "help" ? "min-h-[320px]" : "min-h-[120px]")}
        value={prompts?.[kind].content || ""}
        readOnly={!prompts || reading}
        onChange={(e) => setPromptContent(kind, e.target.value)}
        spellCheck={false}
      />
      {renderSource(kind)}
    </SettingsCard>
  );

  return (
    <SettingsPage title={t("tabs.guidance")} description={t("guidance.placesHint")}>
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

      <SettingsCard>
        <SettingsRow label={t("modals:context.constraints")} help={t("guidance.constraintsScope")}>
          <button
            type="button"
            className={secondaryButtonClass("sm")}
            onClick={() => openPlace(() => openContextPlace("constraints"))}
          >
            {t("guidance.view")}
          </button>
        </SettingsRow>
        <SettingsRow label={t("actors:actorNotes")} help={t("guidance.agentScope")}>
          <ul className="w-full min-w-0 divide-y divide-[var(--glass-border-subtle)]">
            {actors.map((actor) => {
              const text = notes[actor.id]?.trim();
              return (
                <li key={actor.id} className="flex min-w-0 items-center gap-3 py-2 first:pt-0">
                  <span className="shrink-0 text-[13px] font-medium">
                    {actor.title || actor.id}
                  </span>
                  <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-muted)]">
                    {prompts ? text || t("guidance.notWritten") : ""}
                  </span>
                  {readOnly ? null : (
                    <button
                      type="button"
                      className={secondaryButtonClass("sm")}
                      aria-label={`${t("common:edit")} ${actor.title || actor.id}`}
                      onClick={() => openPlace(() => openActorEditor(actor, "notes"))}
                    >
                      {t("common:edit")}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        </SettingsRow>
        <SettingsRow label="AGENTS.md" help={t("guidance.projectScope")}>
          <button
            type="button"
            className={secondaryButtonClass("sm")}
            onClick={() => openPlace(() => openContextPlace("agentsMd"))}
          >
            {t("guidance.view")}
          </button>
        </SettingsRow>
      </SettingsCard>

      <details className="min-w-0">
        <summary className="cursor-pointer text-sm font-medium text-[var(--color-text-primary)]">
          {t("guidance.manualTitle")}
          <span className="ml-3 text-xs font-normal text-[var(--color-text-muted)]">
            {t("guidance.manualHint")}
          </span>
        </summary>
        <div className="mt-4 flex min-w-0 flex-col gap-5">
          {renderCard("preamble")}
          {renderCard("help")}
        </div>
      </details>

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
                {renderCard(expandedKind, true)}
              </div>
            </div>
          </div>
        </BodyPortal>
      ) : null}
    </SettingsPage>
  );
}
