import { useTranslation } from "react-i18next";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { ChevronDownIcon } from "../../Icons";
import { ConstraintList } from "../../../features/constraints/ConstraintList";
import { constraintRows } from "../../../features/constraints/rows";
import type { ConstraintEntry } from "../../../features/constraints/entries";
import {
  useConstraintStore,
  type RemovedConstraint,
} from "../../../features/constraints/useConstraintStore";
import type { CoordinationBrief } from "../../../types";
import { classNames } from "../../../utils/classNames";
import { noteTimestamp, type BriefDraft, type ContextTranslator } from "../model";
import type { ContextModalUi } from "../ui";
import { pressOnSaveShortcut } from "../../../utils/saveShortcut";

interface AttentionCounts {
  blocked: number;
  waitingUser: number;
  pendingHandoffs: number;
}

const NONE_REMOVED: RemovedConstraint[] = [];

interface WorkingSummaryPanelProps {
  tr: ContextTranslator;
  ui: ContextModalUi;
  groupId: string;
  readOnly: boolean;
  startOpen?: boolean;
  /** Whether the Group has been read: until then an empty brief is only an unknown one. */
  loaded: boolean;
  brief: CoordinationBrief | null;
  /** The entries of `brief.constraints`, with what is known about each. */
  constraints: ConstraintEntry[];
  tasksSummary: { active?: number };
  attentionCounts: AttentionCounts;
  unassignedCount: number;
  editingBrief: boolean;
  briefDraft: BriefDraft;
  briefUnsaved: boolean;
  syncBusy: boolean;
  onStartBriefEdit: () => void;
  onCancelBriefEdit: () => void;
  onSaveBrief: () => void;
  onBriefDraftChange: (updater: (prev: BriefDraft) => BriefDraft) => void;
  /** Shows the user's message a constraint came from. */
  onOpenMessage?: (eventId: string) => void;
}

export function WorkingSummaryPanel({
  tr,
  ui,
  groupId,
  readOnly,
  startOpen = false,
  loaded,
  brief,
  constraints,
  editingBrief,
  briefDraft,
  briefUnsaved,
  syncBusy,
  onStartBriefEdit,
  onCancelBriefEdit,
  onSaveBrief,
  onBriefDraftChange,
  onOpenMessage,
}: WorkingSummaryPanelProps) {
  const { i18n } = useTranslation("modals");
  const [summaryExpanded, setSummaryExpanded] = useState(startOpen);
  // Null until the user folds or unfolds them: then the draft decides, so text typed before
  // another view was shown is not hidden on return.
  const [optionalChoice, setOptionalChoice] = useState<boolean | null>(null);
  const optionalOpen =
    optionalChoice ?? Boolean(briefDraft.projectBrief || briefDraft.projectBriefStale);
  // The goal and the focus are clamped until asked for. Whether a line is cut depends on the
  // width, so it is measured, and the key that shows them whole appears only then.
  const [textOpen, setTextOpen] = useState(false);
  const [textCut, setTextCut] = useState(false);
  const textRef = useRef<HTMLDListElement>(null);
  const summaryId = useId();
  const summaryOpen = summaryExpanded || editingBrief;
  const editBrief = () => {
    setSummaryExpanded(true);
    setOptionalChoice(null);
    onStartBriefEdit();
  };
  const hasOverview = Boolean(
    brief?.objective || brief?.current_focus || brief?.project_brief_stale,
  );
  const withdrawn = useConstraintStore((state) =>
    state.groupId === groupId ? state.removed : NONE_REMOVED,
  );
  const rows = useMemo(() => constraintRows(constraints, withdrawn), [constraints, withdrawn]);
  const hasSummary = Boolean(brief?.project_brief || rows.length);
  useEffect(() => {
    const lines = textRef.current;
    if (!lines) return;
    const measure = () => {
      const canFold = [...lines.querySelectorAll("dd")].some((line) => {
        // Once expanded, compare with the two lines the collapsed view would show.
        const height = textOpen ? 2 * parseFloat(getComputedStyle(line).lineHeight) : 0;
        return line.scrollHeight > (height || line.clientHeight) + 1;
      });
      setTextCut(canFold);
      if (!canFold) setTextOpen(false);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(lines);
    return () => observer.disconnect();
  }, [brief?.objective, brief?.current_focus, hasOverview, editingBrief, textOpen]);
  // The key names what it hides. It always says constraints: whoever adds the first one, or
  // takes back removing the last, looks for that word too.
  const inside = [
    tr("context.constraints", "Constraints"),
    constraints.length,
    brief?.project_brief && tr("context.projectBrief", "Project background"),
  ]
    .filter(Boolean)
    .join(" · ");

  const summarySection = (
    <section
      id={summaryId}
      hidden={!summaryOpen}
      className="min-w-0"
      onKeyDownCapture={editingBrief ? pressOnSaveShortcut("[data-goal-save]") : undefined}
    >
      {summaryOpen ? (
        <>
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
              {loaded && !editingBrief && !hasSummary ? (
                <p className={classNames("text-sm", ui.subtleTextClass)}>
                  {tr(
                    "context.emptySummaryHint",
                    "Add constraints that agents must follow, for example: Ask me before ordering.",
                  )}
                </p>
              ) : null}
            </div>
            <div className="flex items-center gap-2">
              {briefUnsaved ? (
                <span data-goal-unsaved className="text-xs font-medium">
                  {tr("context.unsaved", "Unsaved")}
                </span>
              ) : null}
              {editingBrief ? (
                <>
                  <button
                    type="button"
                    onClick={onCancelBriefEdit}
                    disabled={syncBusy}
                    className={ui.buttonSecondaryClass}
                  >
                    {tr("context.cancel", "Cancel")}
                  </button>
                  <button
                    type="button"
                    onClick={onSaveBrief}
                    disabled={syncBusy}
                    className={ui.buttonPrimaryClass}
                    title={tr("context.saveShortcutHint", "Ctrl / ⌘ + Enter to save")}
                    data-goal-save
                  >
                    {syncBusy ? tr("context.saving", "Saving…") : tr("context.saveBrief", "Save")}
                  </button>
                </>
              ) : null}
            </div>
          </div>

          {editingBrief ? (
            <div className="mt-4 space-y-3">
              <label className="block text-sm">
                <span
                  className={classNames(
                    "mb-1 block text-xs font-medium uppercase tracking-wide",
                    ui.mutedTextClass,
                  )}
                >
                  {tr("context.objective", "Objective")}
                </span>
                {/* What is typed while a save is on its way would be lost when the form closes. */}
                <input
                  value={briefDraft.objective}
                  readOnly={syncBusy}
                  onChange={(event) =>
                    onBriefDraftChange((prev) => ({ ...prev, objective: event.target.value }))
                  }
                  className={ui.inputClass}
                  placeholder={tr(
                    "context.objectivePlaceholder",
                    "One sentence: what does success look like?",
                  )}
                />
              </label>
              <label className="block text-sm">
                <span
                  className={classNames(
                    "mb-1 block text-xs font-medium uppercase tracking-wide",
                    ui.mutedTextClass,
                  )}
                >
                  {tr("context.currentFocus", "Current focus")}
                </span>
                <input
                  value={briefDraft.currentFocus}
                  readOnly={syncBusy}
                  onChange={(event) =>
                    onBriefDraftChange((prev) => ({ ...prev, currentFocus: event.target.value }))
                  }
                  className={ui.inputClass}
                  placeholder={tr(
                    "context.currentFocusPlaceholder",
                    "Only when work competes, for example: Check the upgrade first, wording can wait",
                  )}
                />
              </label>
              <details
                open={optionalOpen}
                onToggle={(event) => setOptionalChoice(event.currentTarget.open)}
              >
                <summary className={classNames("cursor-pointer text-sm", ui.subtleTextClass)}>
                  {tr("context.optionalBackground", "Project background (optional)")}
                </summary>
                <div className="mt-3 space-y-3">
                  {/* The fold's own line names the field. */}
                  <textarea
                    aria-label={tr("context.projectBrief", "Project background")}
                    value={briefDraft.projectBrief}
                    readOnly={syncBusy}
                    onChange={(event) =>
                      onBriefDraftChange((prev) => ({ ...prev, projectBrief: event.target.value }))
                    }
                    className={classNames(ui.textareaClass, "min-h-[110px]")}
                    placeholder={tr(
                      "context.projectBriefPlaceholder",
                      "Facts every agent needs, for example: The customer's computers are offline",
                    )}
                  />
                  {brief?.project_brief_stale ? (
                    <label className="flex items-center gap-2 text-sm text-[var(--color-text-primary)]">
                      <input
                        type="checkbox"
                        checked={briefDraft.projectBriefStale}
                        disabled={syncBusy}
                        onChange={({ target: { checked } }) =>
                          onBriefDraftChange((prev) => ({ ...prev, projectBriefStale: checked }))
                        }
                      />
                      {tr("context.projectBriefStale", "Mark project background as stale")}
                    </label>
                  ) : null}
                </div>
              </details>
              <label className="block text-sm">
                <span
                  className={classNames(
                    "mb-1 block text-xs font-medium uppercase tracking-wide",
                    ui.mutedTextClass,
                  )}
                >
                  {tr("context.constraints", "Constraints")}
                </span>
                <textarea
                  value={briefDraft.constraints}
                  readOnly={syncBusy}
                  onChange={(event) =>
                    onBriefDraftChange((prev) => ({ ...prev, constraints: event.target.value }))
                  }
                  className={classNames(ui.textareaClass, "min-h-[110px]")}
                  placeholder={tr(
                    "context.constraintsPlaceholder",
                    "One per line, for example: Ask me before ordering",
                  )}
                />
              </label>
            </div>
          ) : !hasSummary ? null : (
            <div className="mt-3 space-y-3">
              {brief?.project_brief ? (
                <div>
                  <div
                    className={classNames(
                      "text-xs font-medium uppercase tracking-wide",
                      ui.mutedTextClass,
                    )}
                  >
                    {tr("context.projectBrief", "Project background")}
                  </div>
                  <div
                    data-goal-brief
                    className={classNames("mt-1 whitespace-pre-wrap text-sm", ui.subtleTextClass)}
                  >
                    {brief.project_brief}
                  </div>
                </div>
              ) : null}
              {rows.length ? (
                <div className="flex flex-wrap gap-1.5">
                  <div
                    className={classNames(
                      "w-full text-xs font-medium uppercase tracking-wide",
                      ui.mutedTextClass,
                    )}
                  >
                    {tr("context.constraints", "Constraints")}
                  </div>
                  <ConstraintList
                    groupId={groupId}
                    rows={rows}
                    readOnly={readOnly}
                    onOpenMessage={onOpenMessage}
                  />
                </div>
              ) : null}
              {brief?.updated_at ? (
                <p data-goal-edited className={classNames("text-xs", ui.mutedTextClass)}>
                  {tr("context.briefEdited", "Last edited {{time}}", {
                    time: noteTimestamp({ at: brief.updated_at }, i18n?.language),
                  })}
                </p>
              ) : null}
            </div>
          )}
        </>
      ) : null}
    </section>
  );

  // One strip: the objective and focus under their names beside the brief and edit keys,
  // clamped until their own key shows them whole. While editing, the
  // form holds them in the same order, so the strip does not repeat them.
  return (
    <section data-goal-strip data-expanded={summaryOpen || undefined}>
      <div data-goal-head>
        {hasOverview && !editingBrief ? (
          <div data-goal-text>
            <dl ref={textRef} data-goal-lines data-open={textOpen || undefined}>
              <div>
                <dt>{tr("context.objective", "Objective")}</dt>
                <dd data-goal-objective data-empty={brief?.objective ? undefined : ""}>
                  {brief?.objective || tr("context.noObjective", "No objective set")}
                </dd>
              </div>
              {brief?.current_focus ? (
                <div>
                  <dt>{tr("context.currentFocus", "Current focus")}</dt>
                  <dd data-goal-focus>{brief.current_focus}</dd>
                </div>
              ) : null}
            </dl>
            {textCut ? (
              <button
                type="button"
                data-goal-more
                aria-expanded={textOpen}
                onClick={() => setTextOpen((open) => !open)}
              >
                {textOpen
                  ? tr("context.showLess", "Show less")
                  : tr("context.showMore", "Show more")}
              </button>
            ) : null}
            {brief?.project_brief_stale ? (
              <button type="button" onClick={editBrief} data-goal-stale>
                {tr("context.projectBriefNeedsRefresh", "Project background needs refresh")}
              </button>
            ) : null}
          </div>
        ) : null}
        <div data-goal-keys>
          {editingBrief ? null : (
            <>
              <button
                type="button"
                aria-expanded={summaryOpen}
                aria-controls={summaryId}
                onClick={() => setSummaryExpanded((expanded) => !expanded)}
                data-goal-summary-key
              >
                {inside}
                <ChevronDownIcon
                  size={14}
                  aria-hidden="true"
                  className={summaryOpen ? "rotate-180" : ""}
                />
              </button>
              <button type="button" onClick={editBrief} disabled={!loaded} data-goal-edit-key>
                {tr("context.editButton", "Edit")}
              </button>
            </>
          )}
        </div>
      </div>
      {summarySection}
    </section>
  );
}
