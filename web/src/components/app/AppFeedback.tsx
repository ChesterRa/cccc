import { useTranslation } from "react-i18next";
import type { UINotice } from "../../stores/useUIStore";
import { commandInError } from "../../utils/commandError";
import { CommandErrorBody } from "../CommandErrorBody";
import { CommandWords } from "../CommandWords";

/** Daemon errors quote commands in backticks; each quoted command keeps its words whole. */
export function FeedbackText({ text }: { text: string }) {
  const parts = text.split("`");
  if (parts.length < 3) return <>{text}</>;
  return (
    <>
      {parts.map((part, index) => {
        // An unpaired final backtick leaves its text as it was written.
        const quoted = index % 2 === 1 && index < parts.length - 1;
        if (!quoted) return index % 2 === 1 ? `\`${part}` : part;
        return (
          <code key={index}>
            <CommandWords command={part} />
          </code>
        );
      })}
    </>
  );
}

type AppFeedbackProps = {
  webReadOnly: boolean;
  errorMsg: string;
  notice: UINotice | null;
  /** The selected Group shows its terminals rather than its messages. */
  terminalView?: boolean;
  dismissError: () => void;
  dismissNotice: (expected: UINotice) => void;
};

export function AppFeedback({
  webReadOnly,
  errorMsg,
  notice,
  terminalView = false,
  dismissError,
  dismissNotice,
}: AppFeedbackProps) {
  const { t } = useTranslation("layout");

  const commandError = errorMsg ? commandInError(errorMsg) : null;

  if (webReadOnly || (!errorMsg && !notice)) {
    return null;
  }

  // Feedback starts below the controls at the top of the screen so it never covers them. On a
  // phone that is the top bar plus the message filter row (44px), or in the terminal view the
  // pane title bar, whose page controls take a second row there (32px + 44px). On wider screens
  // it is the page header (h-11) plus the tallest view toolbar, a terminal pane header (min-h-11
  // with a coarse pointer), and there the feedback sits at the right. A version or update notice
  // above the shell moves all of these down by its height.
  const phoneTop = terminalView
    ? "top-[calc(var(--app-mobile-header-top,0px)+var(--app-mobile-header-height,48px)+85px)]"
    : "top-[calc(var(--app-mobile-header-top,0px)+var(--app-mobile-header-height,48px)+52px)]";
  return (
    <div
      className={`pointer-events-none fixed inset-x-0 ${phoneTop} z-[1200] flex flex-col items-center gap-3 px-4 md:top-[calc(var(--app-top-notice-height,0px)+5.5rem+0.75rem)] md:items-end`}
      data-app-feedback
    >
      {errorMsg ? (
        <div
          className={`pointer-events-auto flex w-full max-w-xl gap-3 px-4 py-3 text-sm text-[var(--destructive)] glass-modal ${commandError ? "items-start" : "items-center"}`}
          role="alert"
        >
          {commandError ? (
            <CommandErrorBody key={errorMsg} error={commandError} original={errorMsg} />
          ) : (
            // A very long error scrolls inside itself, so its close button stays on screen.
            <span className="max-h-[50dvh] min-w-0 flex-1 overflow-y-auto break-words leading-6">
              <FeedbackText text={errorMsg} />
            </span>
          )}
          <button
            type="button"
            className="glass-btn flex h-10 w-10 shrink-0 items-center justify-center p-2"
            onClick={dismissError}
            aria-label={t("layout:dismissError")}
          >
            <span aria-hidden="true">×</span>
          </button>
        </div>
      ) : null}

      {notice ? <AppNoticeFeedback notice={notice} dismissNotice={dismissNotice} /> : null}
    </div>
  );
}

export function AppNoticeFeedback({
  notice,
  dismissNotice,
  nearComposer = false,
}: {
  notice: UINotice;
  dismissNotice: (expected: UINotice) => void;
  nearComposer?: boolean;
}) {
  const { t } = useTranslation("common");
  return (
    <div
      className="pointer-events-auto flex w-full max-w-xl items-center gap-3 px-4 py-3 text-sm text-[var(--color-text-primary)] glass-modal"
      role="status"
    >
      <span className="max-h-[50dvh] min-w-0 flex-1 overflow-y-auto whitespace-pre-line break-words">
        {notice.message}
      </span>
      {notice.onAction && notice.actionLabel ? (
        <button
          type="button"
          className={`glass-btn px-2 py-1 text-xs${nearComposer ? " min-h-11" : ""}`}
          onClick={() => {
            notice.onAction?.();
            dismissNotice(notice);
          }}
          data-lcd-key
        >
          <span className="inline-block">{notice.actionLabel}</span>
        </button>
      ) : null}
      <button
        type="button"
        className="glass-btn flex min-h-[36px] min-w-[36px] items-center justify-center p-2 text-[var(--color-text-secondary)]"
        onClick={() => dismissNotice(notice)}
        aria-label={t("dismiss")}
      >
        <span aria-hidden="true">×</span>
      </button>
    </div>
  );
}
