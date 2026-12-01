import { useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, commandInError } from "../../utils/commandError";
import { copyTextToClipboard } from "../../utils/copy";

type AppNotice = { message: string; actionLabel?: string; onAction?: () => void };

/**
 * Daemon errors quote commands in backticks. Render each word of one as an inline block, so a
 * word that fits on a line, such as `--runtime`, never breaks at its hyphens; a word wider than
 * the line, such as a 32-character ID, still wraps inside its block. The copied text stays the
 * original.
 */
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
            {part.split(/(\s+)/).map((word, wordIndex) =>
              /^\s+$/.test(word) || !word ? (
                word
              ) : (
                <span key={wordIndex} className="inline-block max-w-full [overflow-wrap:anywhere]">
                  {word}
                </span>
              ),
            )}
          </code>
        );
      })}
    </>
  );
}

/**
 * An error whose fix is a command: says what to do in plain words, shows the command on its own
 * line with a key that copies it, and keeps the original message one click away.
 */
function CommandErrorBody({ error, original }: { error: CommandError; original: string }) {
  const { t } = useTranslation("layout");
  const [copied, setCopied] = useState<"" | "done" | "failed">("");
  const copy = async () => {
    setCopied((await copyTextToClipboard(error.command)) ? "done" : "failed");
  };
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-2" data-command-error={error.kind}>
      <p className="leading-6">
        {t(
          error.kind === "antigravity_acp_login"
            ? "commandError.antigravityAcpLogin"
            : "commandError.generic",
        )}
      </p>
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <code className="min-w-0 flex-1 basis-64 rounded-lg bg-[var(--glass-tab-bg)] px-3 py-2 font-mono text-xs break-words text-[var(--color-text-primary)]">
          {error.command}
        </code>
        <button
          type="button"
          className="glass-btn shrink-0 px-3 py-2 text-xs text-[var(--color-text-primary)]"
          onClick={() => void copy()}
          data-lcd-key
        >
          {t(
            copied === "done"
              ? "commandError.copied"
              : copied === "failed"
                ? "commandError.copyFailed"
                : "commandError.copy",
          )}
        </button>
      </div>
      <details className="text-xs text-[var(--color-text-secondary)]">
        <summary className="cursor-pointer">{t("commandError.details")}</summary>
        <p className="mt-1 break-words leading-5">{original}</p>
      </details>
    </div>
  );
}

type AppFeedbackProps = {
  webReadOnly: boolean;
  errorMsg: string;
  notice: AppNotice | null;
  dismissError: () => void;
  dismissNotice: () => void;
};

export function AppFeedback({
  webReadOnly,
  errorMsg,
  notice,
  dismissError,
  dismissNotice,
}: AppFeedbackProps) {
  const { t } = useTranslation(["layout", "common"]);

  const commandError = errorMsg ? commandInError(errorMsg) : null;

  const handleNoticeAction = () => {
    if (!notice?.onAction) return;
    notice.onAction();
    dismissNotice();
  };

  if (webReadOnly || (!errorMsg && !notice)) {
    return null;
  }

  return (
    <div className="pointer-events-none fixed inset-x-0 top-4 z-[1200] flex flex-col items-center gap-3 px-4">
      {errorMsg ? (
        <div
          className={`pointer-events-auto flex w-full max-w-xl gap-3 px-4 py-3 text-sm text-[var(--destructive)] glass-modal ${commandError ? "items-start" : "items-center"}`}
          role="alert"
        >
          {commandError ? (
            <CommandErrorBody key={errorMsg} error={commandError} original={errorMsg} />
          ) : (
            <span className="min-w-0 flex-1 break-words leading-6">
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

      {notice ? (
        <div
          className="pointer-events-auto flex w-full max-w-xl items-center gap-3 px-4 py-3 text-sm text-[var(--color-text-primary)] glass-modal"
          role="status"
        >
          <span className="min-w-0 flex-1 break-words">{notice.message}</span>
          {notice.onAction && notice.actionLabel ? (
            <button
              type="button"
              className="glass-btn px-2 py-1 text-xs"
              onClick={handleNoticeAction}
              data-lcd-key
            >
              <span className="inline-block">{notice.actionLabel}</span>
            </button>
          ) : null}
          <button
            type="button"
            className="glass-btn flex min-h-[36px] min-w-[36px] items-center justify-center p-2 text-[var(--color-text-secondary)]"
            onClick={dismissNotice}
            aria-label={t("common:dismiss")}
          >
            <span aria-hidden="true">×</span>
          </button>
        </div>
      ) : null}
    </div>
  );
}
