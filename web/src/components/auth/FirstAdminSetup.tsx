import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { createAccessToken } from "../../services/api";
import { copyTextToClipboard } from "../../utils/copy";
import { Button } from "../ui/button";
import { Input } from "../ui/input";

export function FirstAdminSetup({
  error,
  submitting,
  onContinue,
  onSignIn,
}: {
  error: string;
  submitting: boolean;
  onContinue: () => Promise<void>;
  onSignIn?: () => void;
}) {
  const { t } = useTranslation(["layout", "settings", "common"]);
  const [label, setLabel] = useState("");
  const [code, setCode] = useState("");
  const [creating, setCreating] = useState(false);
  const [problem, setProblem] = useState("");
  const [token, setToken] = useState("");
  const [copied, setCopied] = useState(false);
  const [readOnly, setReadOnly] = useState(false);

  async function create(event: FormEvent) {
    event.preventDefault();
    if (creating || !label.trim() || !code.trim()) return;
    setCreating(true);
    setProblem("");
    const result = await createAccessToken(label.trim(), true, [], undefined, code.trim());
    setCreating(false);
    setCode("");
    if (result.ok && result.result.access_token?.token) {
      setToken(result.result.access_token.token);
    } else if (!result.ok && result.error.code === "read_only") {
      setReadOnly(true);
    } else {
      setProblem(t("setupFailed"));
    }
  }

  async function copy() {
    const ok = await copyTextToClipboard(token);
    setCopied(ok);
    setProblem(ok ? "" : t("common:copyFailed"));
  }

  return (
    <div className="fixed inset-0 flex overflow-y-auto bg-[var(--color-bg-primary)] px-4 py-6">
      <div className="glass-modal m-auto w-full max-w-sm space-y-4 p-6 text-sm">
        <header className="space-y-1 text-center">
          <h1 className="text-lg font-semibold">
            {token ? t("settings:webAccess.newTokenTitle") : t("setupTitle")}
          </h1>
          <p className="break-all text-xs text-[var(--color-text-muted)]">
            {window.location.origin}
          </p>
        </header>
        {readOnly ? (
          <p role="alert">{t("setupReadOnly")}</p>
        ) : token ? (
          <>
            <p>{t("settings:webAccess.newTokenHint")}</p>
            <div
              className="select-all break-all rounded-lg bg-[var(--color-bg-primary)] p-3 font-mono text-xs"
              data-settings-code
            >
              {token}
            </div>
            <Button type="button" variant="secondary" className="w-full" onClick={copy}>
              {t(copied ? "settings:webAccess.copied" : "settings:webAccess.copyToken")}
            </Button>
            <Button
              type="button"
              className="w-full"
              disabled={submitting}
              onClick={() => void onContinue()}
            >
              {t(submitting ? "verifying" : "setupContinue")}
            </Button>
          </>
        ) : (
          <form onSubmit={create} className="space-y-4">
            <p className="break-words leading-6 text-[var(--color-text-secondary)]">
              {t("setupHint")}
            </p>
            <label className="block space-y-1">
              <span>{t("settings:webAccess.userIdLabel")}</span>
              <Input
                value={label}
                onChange={(e) => setLabel(e.target.value)}
                placeholder={t("settings:webAccess.userIdPlaceholder")}
                autoComplete="off"
                required
              />
            </label>
            <label className="block space-y-1">
              <span>{t("setupCode")}</span>
              <Input
                type="password"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                disabled={creating}
                autoComplete="one-time-code"
                required
              />
            </label>
            <Button
              type="submit"
              className="w-full"
              disabled={creating || !label.trim() || !code.trim()}
            >
              {t(creating ? "settings:webAccess.creating" : "settings:webAccess.createAccessToken")}
            </Button>
          </form>
        )}
        {(problem || error) && (
          <p role="alert" data-status-tone="error">
            {problem || error}
          </p>
        )}
        {onSignIn && !token && (
          <Button
            type="button"
            variant="secondary"
            className="w-full"
            disabled={creating}
            onClick={onSignIn}
          >
            {t("signIn")}
          </Button>
        )}
      </div>
    </div>
  );
}
