import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { CommandError } from "../utils/commandError";
import { copyTextToClipboard } from "../utils/copy";
import { CommandWords } from "./CommandWords";

/**
 * An error whose fix is a command: says what to do in plain words, shows the command on its own
 * line with a key that copies it, and keeps the original message one click away. The app's error
 * toast and the member settings dialog both show it, so the fix looks the same in either place.
 */
export function CommandErrorBody({ error, original }: { error: CommandError; original: string }) {
  const { t } = useTranslation("layout");
  const [copied, setCopied] = useState<"" | "done" | "failed">("");
  const copy = async () => {
    setCopied((await copyTextToClipboard(error.command)) ? "done" : "failed");
  };
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-2" data-command-error={error.kind}>
      <p className="leading-6">{t("commandError.runtimeLogin", { runtime: error.runtime })}</p>
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <code className="min-w-0 flex-1 basis-64 rounded-lg bg-[var(--glass-tab-bg)] px-3 py-2 font-mono text-xs text-[var(--color-text-primary)]">
          <CommandWords command={error.command} />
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
