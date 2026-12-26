import React, { useEffect, useState, useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { adoptPageCredential } from "../hooks/useComposerDraftKeep";
import * as api from "../services/api";
import { webIdentityKey } from "../stores/composerDraftKeep";
import { useUIStore } from "../stores/useUIStore";
import type { WebAccessSession } from "../types";
import { isTransientApiFailure } from "../utils/transientApiFailure";
import { AuthTokenLoginForm } from "./auth/AuthTokenLoginForm";
import { FirstAdminSetup } from "./auth/FirstAdminSetup";

type AuthStatus = "checking" | "authenticated" | "login" | "setup";

function needsTokenLogin(resp: api.ApiResponse<unknown>): boolean {
  return !resp.ok && api.isAuthRequiredErrorCode(resp.error?.code);
}

/** Settle whose page this is before the app shows anything, such as a previous person's draft. */
function admitCredential(session: WebAccessSession | null | undefined): void {
  const credential = webIdentityKey(session);
  adoptPageCredential(credential);
  useUIStore.getState().setWebIdentityKey(credential);
}

export function AuthGate({
  children,
  requireAdmin = false,
}: {
  children: React.ReactNode;
  requireAdmin?: boolean;
}) {
  const initialForceLogin = api.shouldForceTokenLogin();
  const forceLoginRef = useRef(initialForceLogin);
  const bootstrapRequiredRef = useRef(false);
  const admittedRef = useRef(false);
  const [status, setStatus] = useState<AuthStatus>("checking");
  const [hasExistingTokens, setHasExistingTokens] = useState(false);
  const [error, setError] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const { t } = useTranslation("layout");

  // Establish the HttpOnly session cookie before opening any SSE/WebSocket.
  // Existing browsers may still hold only the header token in sessionStorage.
  useEffect(() => {
    if (forceLoginRef.current) {
      api.clearAuthToken();
      if (requireAdmin) {
        setStatus("login");
        return;
      }
    }
    let cancelled = false;
    void api.fetchWebAccessSession().then(async (session) => {
      if (cancelled) return;
      const access = session.ok ? session.result?.web_access_session : undefined;
      const bootstrapRequired = Boolean(access?.bootstrap_required);
      // A local browser may already be an administrator without any stored tokens.
      // An anonymous browser cannot list Groups until the first administrator is set up.
      if (!requireAdmin && bootstrapRequired && access?.current_browser_signed_in === false) {
        bootstrapRequiredRef.current = true;
        setHasExistingTokens(access.login_active);
        setStatus("setup");
        return;
      }
      if (forceLoginRef.current) {
        setStatus("login");
        return;
      }
      bootstrapRequiredRef.current = bootstrapRequired;
      if (requireAdmin && (!access?.is_admin || !access.current_browser_signed_in)) {
        if (admittedRef.current && !session.ok && isTransientApiFailure(session.error)) return;
        api.clearAuthToken();
        setStatus("login");
        if (session.ok) setError(t("connect.adminRequired"));
        return;
      }
      if (bootstrapRequired) {
        admitCredential(access);
        setStatus("authenticated");
        return;
      }
      const resp = session.ok ? await api.fetchGroups() : session;
      if (cancelled) return;
      if (resp.ok) {
        admittedRef.current = true;
        admitCredential(access);
        setStatus("authenticated");
      } else if (needsTokenLogin(resp)) {
        api.clearAuthToken();
        setStatus("login");
      } else {
        // Do not block startup for service reachability or other app-level errors.
        if (session.ok) admitCredential(session.result?.web_access_session);
        setStatus("authenticated");
      }
    });
    return () => {
      cancelled = true;
    };
  }, [requireAdmin, t]);

  // Subscribe to mid-session 401s so the gate re-appears.
  useEffect(() => {
    return api.onAuthRequired(() => {
      if (bootstrapRequiredRef.current) return;
      api.clearAuthToken();
      setStatus("login");
    });
  }, []);

  useEffect(() => {
    if (!requireAdmin || status !== "authenticated") return;
    let cancelled = false;
    const timer = window.setInterval(() => {
      void api.fetchWebAccessSession().then((response) => {
        if (cancelled) return;
        // Preserve an admitted workbench through transient connectivity failures.
        // Admission and the independent frame-proof deadline still apply.
        if (!response.ok && isTransientApiFailure(response.error)) return;
        if (
          !response.ok ||
          !response.result?.web_access_session?.is_admin ||
          !response.result?.web_access_session?.current_browser_signed_in
        ) {
          api.clearAuthToken();
          setError(t("connect.adminRequired"));
          setStatus("login");
        }
      });
    }, 15000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [requireAdmin, status, t]);

  const handleSubmit = useCallback(
    async (token: string | null) => {
      // First-admin creation already set the cookie. Keep the new token out of storage.
      const trimmed = token?.trim();
      if (token !== null && !trimmed) return;
      setSubmitting(true);
      setError("");
      if (trimmed) api.setAuthToken(trimmed);
      else api.clearAuthToken();
      const session = await api.fetchWebAccessSession();
      if (!session.ok) {
        setSubmitting(false);
        api.clearAuthToken();
        setError(
          needsTokenLogin(session)
            ? t("tokenIncorrect")
            : session.error?.message || t("connectionFailed"),
        );
        return;
      }

      if (
        (requireAdmin || token === null) &&
        (!session.result.web_access_session?.is_admin ||
          !session.result.web_access_session?.current_browser_signed_in)
      ) {
        api.clearAuthToken();
        setSubmitting(false);
        setError(t(requireAdmin ? "connect.adminRequired" : "connectionFailed"));
        return;
      }

      // Validate that Set-Cookie really took effect before discarding the bearer.
      api.clearAuthToken();
      const resp = await api.fetchGroups();
      setSubmitting(false);
      if (resp.ok) {
        bootstrapRequiredRef.current = false;
        forceLoginRef.current = false;
        admittedRef.current = true;
        api.clearForceTokenLogin();
        admitCredential(session.result.web_access_session);
        setStatus("authenticated");
      } else {
        if (trimmed) api.setAuthToken(trimmed);
        setError(
          needsTokenLogin(resp)
            ? t("connectionFailed")
            : resp.error?.message || t("connectionFailed"),
        );
      }
    },
    [requireAdmin, t],
  );

  if (status === "checking") {
    return (
      <div className="fixed inset-0 flex items-center justify-center bg-[var(--color-bg-primary)]">
        <div className="text-sm text-[var(--color-text-tertiary)]">{t("connecting")}</div>
      </div>
    );
  }

  if (status === "authenticated") {
    return <>{children}</>;
  }

  if (status === "setup") {
    return (
      <FirstAdminSetup
        error={error}
        submitting={submitting}
        onContinue={() => handleSubmit(null)}
        onSignIn={hasExistingTokens ? () => setStatus("login") : undefined}
      />
    );
  }

  return (
    <AuthTokenLoginForm
      error={error}
      submitting={submitting}
      onSubmit={handleSubmit}
      requireAdmin={requireAdmin}
    />
  );
}
