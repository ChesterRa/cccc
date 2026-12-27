// SetupChecklist renders the setup guidance steps.
import { classNames } from "../../utils/classNames";
import { useCopyFeedback } from "../../hooks/useCopyFeedback";
import { useTranslation } from "react-i18next";

export interface SetupChecklistProps {
  isDark: boolean;
  selectedGroupId: string;
  busy: string;
  needsScope: boolean;
  needsActors: boolean;
  needsStart: boolean;
  pausedMembers?: readonly { id: string; label: string; reason: string; open: () => void }[];
  /** Every enabled member is a session in the user's own terminal here, and none is running. */
  needsNativeResume?: boolean;
  onAddAgent: () => void;
  /** One key per agent CLI on this computer, in place of the button that opens the form. */
  quickAdd?: (fallback: React.ReactNode) => React.ReactNode;
  onStartGroup: () => void;
  /** Opens the member page that names the session's state and its resume command. */
  onOpenNativeRecovery?: () => void;
  /** Compact mode is used above the message list. */
  variant?: "compact" | "full";
}

export function SetupChecklist({
  isDark,
  selectedGroupId,
  busy,
  needsScope,
  needsActors,
  needsStart,
  pausedMembers,
  needsNativeResume = false,
  onAddAgent,
  quickAdd,
  onStartGroup,
  onOpenNativeRecovery,
  variant = "compact",
}: SetupChecklistProps) {
  const isCompact = variant === "compact";
  const { t } = useTranslation("chat");
  const copyWithFeedback = useCopyFeedback();
  const attachCmd = `cccc attach . --group ${selectedGroupId}`;
  const copyKey = (
    <button
      type="button"
      className={classNames(
        "flex-shrink-0 rounded-lg px-2 py-1 min-h-[36px] flex items-center text-[11px] font-medium border pointer-fine:min-h-8 pointer-fine:text-[13px]",
        isDark
          ? "border-slate-700 text-slate-300 hover:bg-slate-800"
          : "border-gray-200 text-gray-700 hover:bg-gray-50",
      )}
      data-lcd-key
      onClick={() => {
        void copyWithFeedback(attachCmd, {
          successMessage: t("common:copied"),
          errorMessage: t("common:copyFailed"),
        });
      }}
    >
      {t("common:copy")}
    </button>
  );

  const quickKeys = isCompact || needsScope ? undefined : quickAdd;
  const addHint = (
    <div
      className={classNames(
        isCompact ? "text-[11px] truncate" : "mt-1 text-[11px]",
        isDark ? "text-slate-500" : "text-gray-500",
      )}
      data-status-tone="muted"
    >
      {t("addForemanFirst")}
    </div>
  );
  const addButton = (
    <button
      type="button"
      className={classNames(
        "flex-shrink-0 font-semibold border border-[rgb(35,36,37)] bg-[rgb(35,36,37)] text-white hover:border-black hover:bg-black dark:border-white dark:bg-white dark:text-[rgb(35,36,37)] dark:hover:border-white dark:hover:bg-white/92",
        isCompact
          ? "rounded-xl px-3 py-1.5 min-h-[36px] flex items-center text-[11px] pointer-fine:min-h-8 pointer-fine:text-[13px]"
          : "mt-3 w-full rounded-xl px-4 py-2 text-sm pointer-fine:min-h-9 pointer-fine:py-1.5",
      )}
      onClick={onAddAgent}
      data-lcd-primary
    >
      <span className="inline-block">{t("addAgentButton")}</span>
    </button>
  );

  // Nothing to show.
  if (!needsScope && !needsActors && !needsStart && !needsNativeResume) {
    if (!isCompact) {
      return (
        <div
          className={classNames("text-xs mt-4", isDark ? "text-slate-400" : "text-gray-500")}
          data-status-tone="muted"
        >
          {t("teamReady")}
        </div>
      );
    }
    return null;
  }

  return (
    <div
      className={classNames("space-y-2", isCompact && "chat-reading-width")}
      role="region"
      aria-label={t("setupChecklist")}
      data-setup-checklist={isCompact ? "compact" : "full"}
    >
      {/* Attach Scope: above the messages, the title and hint share one line and the
          command sits beside the copy key, like the other compact steps. */}
      {needsScope && isCompact && (
        <div
          className={classNames(
            "flex items-center justify-between gap-3 rounded-xl border px-3 py-2",
            isDark ? "border-slate-700 bg-slate-900/60" : "border-gray-200 bg-white",
          )}
          data-setup-step
        >
          <div className="min-w-0">
            <div className="flex flex-wrap items-baseline gap-x-2">
              <span
                className={classNames(
                  "text-xs font-medium",
                  isDark ? "text-slate-200" : "text-gray-800",
                )}
              >
                {t("attachProjectFolder")}
              </span>
              <span
                className={classNames("text-[11px]", isDark ? "text-slate-500" : "text-gray-500")}
                data-status-tone="muted"
              >
                {t("attachProjectFolderHint")}
              </span>
            </div>
            <code
              className={classNames(
                "block truncate text-[11px]",
                isDark ? "text-slate-300" : "text-gray-700",
              )}
              title={attachCmd}
            >
              {attachCmd}
            </code>
          </div>
          {copyKey}
        </div>
      )}

      {needsScope && !isCompact && (
        <div
          className={classNames(
            "rounded-2xl border p-4 text-left",
            isDark ? "border-slate-700/50 bg-slate-900/40" : "border-gray-200 bg-white/70",
          )}
          data-setup-step
        >
          <div className="text-xs font-semibold">{t("attachProjectFolder")}</div>
          <div
            className={classNames("mt-1 text-[11px]", isDark ? "text-slate-500" : "text-gray-500")}
            data-status-tone="muted"
          >
            {t("attachProjectFolderHint")}
          </div>
          <div
            className={classNames(
              "mt-2 flex items-center justify-between gap-2 text-[11px]",
              isDark ? "text-slate-500" : "text-gray-500",
            )}
          >
            <code className={classNames("truncate", isDark ? "text-slate-300" : "text-gray-700")}>
              {attachCmd}
            </code>
            {copyKey}
          </div>
        </div>
      )}

      {/* Add Agent */}
      {needsActors && (
        <div
          className={classNames(
            isCompact
              ? "flex items-center justify-between gap-3 rounded-xl border px-3 py-2"
              : "rounded-2xl border p-4 text-left",
            isDark
              ? isCompact
                ? "border-slate-700 bg-slate-900/60"
                : "border-slate-700/50 bg-slate-900/40"
              : isCompact
                ? "border-gray-200 bg-white"
                : "border-gray-200 bg-white/70",
          )}
          data-setup-step
        >
          <div className={isCompact ? "min-w-0" : ""}>
            <div
              className={classNames(
                "text-xs font-medium",
                isDark ? "text-slate-200" : "text-gray-800",
              )}
            >
              {isCompact ? t("addAgent") : ""}
            </div>
            {!isCompact && <div className="text-xs font-semibold">{t("addAgent")}</div>}
            {!quickKeys && addHint}
          </div>
          {quickKeys ? (
            <div className="mt-1">
              {quickKeys(
                <>
                  {addHint}
                  {addButton}
                </>,
              )}
            </div>
          ) : (
            addButton
          )}
        </div>
      )}

      {/* Resume native sessions: CCCC cannot start a session the user opened in a terminal. */}
      {needsNativeResume && (
        <div
          className={classNames(
            isCompact
              ? "flex items-center justify-between gap-3 rounded-xl border px-3 py-2"
              : "rounded-2xl border p-4 text-left",
            isDark
              ? isCompact
                ? "border-slate-700 bg-slate-900/60"
                : "border-slate-700/50 bg-slate-900/40"
              : isCompact
                ? "border-gray-200 bg-white"
                : "border-gray-200 bg-white/70",
          )}
          data-setup-step
        >
          <div className="min-w-0">
            <div
              className={classNames(
                isCompact ? "text-xs font-medium" : "text-xs font-semibold",
                isDark ? "text-slate-200" : "text-gray-800",
              )}
            >
              {t("resumeNativeSessions")}
            </div>
            <div
              className={classNames(
                isCompact ? "text-[11px]" : "mt-1 text-[11px]",
                isDark ? "text-slate-500" : "text-gray-500",
              )}
              data-status-tone="muted"
            >
              {t("resumeNativeSessionsHint")}
            </div>
          </div>
          {onOpenNativeRecovery && (
            <button
              type="button"
              className={classNames(
                "flex-shrink-0 rounded-lg px-2 py-1 min-h-[36px] flex items-center justify-center text-[11px] font-medium border pointer-fine:min-h-8 pointer-fine:text-[13px]",
                isCompact ? "" : "mt-3 w-full",
                isDark
                  ? "border-slate-700 text-slate-300 hover:bg-slate-800"
                  : "border-gray-200 text-gray-700 hover:bg-gray-50",
              )}
              data-lcd-key
              onClick={onOpenNativeRecovery}
            >
              {t("showResumeSteps")}
            </button>
          )}
        </div>
      )}

      {/* Start Group */}
      {needsStart && (
        <div
          className={classNames(
            isCompact
              ? "flex items-center justify-between gap-3 rounded-xl border px-3 py-2"
              : "rounded-2xl border p-4 text-left",
            isDark
              ? isCompact
                ? "border-slate-700 bg-slate-900/60"
                : "border-slate-700/50 bg-slate-900/40"
              : isCompact
                ? "border-gray-200 bg-white"
                : "border-gray-200 bg-white/70",
          )}
          data-setup-step
        >
          <div className={isCompact ? "min-w-0" : ""}>
            <div
              className={classNames(
                "text-xs font-medium",
                isDark ? "text-slate-200" : "text-gray-800",
              )}
            >
              {isCompact ? t("startGroup") : ""}
            </div>
            {!isCompact && <div className="text-xs font-semibold">{t("startGroup")}</div>}
            {!isCompact && pausedMembers?.length ? (
              pausedMembers.map(({ id, label, reason, open }) => (
                <button
                  key={id}
                  type="button"
                  className="mt-1 flex min-h-[44px] w-full items-center rounded-xl border px-3 text-left text-xs break-words pointer-fine:min-h-9"
                  data-status-tone="warning"
                  data-member-terminal={id}
                  onClick={open}
                >
                  {t("memberStartupPaused", { label, reason: t(`actors:${reason}`) })}
                </button>
              ))
            ) : (
              <div
                className={classNames(
                  isCompact ? "text-[11px] truncate" : "mt-1 text-[11px]",
                  isDark ? "text-slate-500" : "text-gray-500",
                )}
                data-status-tone="muted"
              >
                {t("launchAgents")}
              </div>
            )}
          </div>
          <button
            type="button"
            className={classNames(
              "flex-shrink-0 font-semibold border border-[rgb(35,36,37)] bg-[rgb(35,36,37)] text-white hover:border-black hover:bg-black dark:border-white dark:bg-white dark:text-[rgb(35,36,37)] dark:hover:border-white dark:hover:bg-white/92",
              isCompact
                ? "rounded-xl px-3 py-1.5 min-h-[36px] flex items-center text-[11px] pointer-fine:min-h-8 pointer-fine:text-[13px]"
                : "mt-3 w-full rounded-xl px-4 py-2 text-sm pointer-fine:min-h-9 pointer-fine:py-1.5",
              busy === "group-start" ? "opacity-60" : "",
            )}
            onClick={onStartGroup}
            disabled={busy === "group-start"}
            data-lcd-primary
          >
            <span className="inline-block">
              {busy === "group-start"
                ? t("starting")
                : isCompact
                  ? t("start")
                  : t("startGroupButton")}
            </span>
          </button>
        </div>
      )}
    </div>
  );
}
