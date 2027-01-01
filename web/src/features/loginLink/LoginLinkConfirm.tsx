import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { AuthBrandHeader } from "../../components/auth/AuthBrandHeader";
import { Button } from "../../components/ui/button";
import { focusFirst, useModalA11y } from "../../hooks/useModalA11y";
import {
  clearAuthToken,
  clearForceTokenLogin,
  exchangeWebLogin,
  type WebLoginExchange,
} from "../../services/api";
import type { LoginLink } from "./loginLink";

type Phase = "confirm" | "submitting" | Exclude<WebLoginExchange, "signed_in">;

const PROBLEM_TEXT: Partial<Record<Phase, string>> = {
  expired: "loginLink.expired",
  failed: "loginLink.failed",
  origin_mismatch: "loginLink.originMismatch",
};

/** Nothing is redeemed until someone on this device chooses Sign In. */
export function LoginLinkConfirm({
  link,
  onDismiss,
  onSignedIn,
}: {
  link: LoginLink;
  onDismiss: () => void;
  onSignedIn: () => void;
}) {
  const { t } = useTranslation(["layout", "common"]);
  const [phase, setPhase] = useState<Phase>(link.code ? "confirm" : "expired");
  const canSignIn = phase === "confirm" || phase === "submitting" || phase === "failed";
  const problem = PROBLEM_TEXT[phase];
  // It may cover an open app: keep focus inside, and let Escape cancel unless a request is out.
  const { modalRef } = useModalA11y(true, () => {
    if (phase !== "submitting") onDismiss();
  });
  // The buttons are disabled while a request is out, which drops the focus: give it back to
  // the next step, Sign In again or Close.
  useEffect(() => {
    if (phase !== "submitting" && modalRef.current) focusFirst(modalRef.current);
  }, [phase, modalRef]);

  async function signIn() {
    if (!link.code || phase === "submitting") return;
    setPhase("submitting");
    const result = await exchangeWebLogin(link.code);
    if (result !== "signed_in") {
      setPhase(result);
      return;
    }
    // The new cookie decides who this page is only once a stored bearer and a signed-out
    // tab's forced login are gone.
    clearAuthToken();
    clearForceTokenLogin();
    onSignedIn();
  }

  return (
    <div
      ref={modalRef}
      role="dialog"
      aria-modal="true"
      aria-labelledby="login-link-title"
      className="fixed inset-0 z-[1400] flex overflow-y-auto bg-[var(--color-bg-primary)] px-4 pb-[max(1rem,env(safe-area-inset-bottom))] pt-[max(1rem,env(safe-area-inset-top))]"
    >
      <div className="glass-modal m-auto w-full max-w-sm p-6">
        <AuthBrandHeader>
          <p
            id="login-link-title"
            className="text-center text-sm text-[var(--color-text-tertiary)]"
          >
            {t("loginLink.title")}
          </p>
        </AuthBrandHeader>
        {canSignIn ? (
          <p className="text-sm text-[var(--color-text-secondary)]">{t("loginLink.body")}</p>
        ) : null}
        {problem ? (
          <p role="alert" data-status-tone="error" className="mt-3 text-sm">
            {t(problem)}
          </p>
        ) : null}
        {canSignIn ? (
          <>
            <Button
              type="button"
              disabled={phase === "submitting"}
              onClick={() => void signIn()}
              className="mt-4 w-full disabled:opacity-70"
            >
              {phase === "submitting" ? t("verifying") : t("signIn")}
            </Button>
            <Button
              type="button"
              variant="secondary"
              disabled={phase === "submitting"}
              onClick={onDismiss}
              className="mt-2 w-full"
            >
              {t("common:cancel")}
            </Button>
          </>
        ) : (
          <Button type="button" variant="secondary" onClick={onDismiss} className="mt-4 w-full">
            {t("common:close")}
          </Button>
        )}
      </div>
    </div>
  );
}
