import React from "react";
import ReactDOM from "react-dom/client";
import { i18nReady } from "./i18n";
import "./index.css";
import { useBrandingStore } from "./stores";
import { applyBrandingToDocument, DEFAULT_WEB_BRANDING } from "./utils/branding";
import { applyTextScale, getStoredTextScale } from "./utils/textScale";
import { applyUiStylePrefs, getUiStylePrefs } from "./utils/uiStyle";
import { markFailedPreloads, recoverDynamicImportError } from "./utils/vitePreloadRecovery";
import { cleanupLegacyWorkers } from "./features/pushNotifications/legacyWorkers";
import { receivePushTargets } from "./features/pushNotifications/navigation";
import { WebRoot } from "./WebRoot";
import { reloadForFailedPart } from "./features/connect/reloadPage";
import { isConnectFramePath } from "./features/connect/protocol";
import { takeLoginLink } from "./features/loginLink/loginLink";

// First of all: a one-time sign-in code must leave the address before anything copies it.
const loginLink = isConnectFramePath(window.location.pathname) ? null : takeLoginLink();

// Before anything renders, so that a notification click reaching a starting page is kept.
receivePushTargets();

function reloadAfterStaleModuleError(error: unknown): boolean {
  return recoverDynamicImportError(error, () => void reloadForFailedPart());
}

markFailedPreloads();
// The import still fails with its own error, which the part that loads it shows until a reload.
window.addEventListener("vite:preloadError", () => void reloadForFailedPart());

// Development imports are not wrapped by Vite's production preload helper.
window.addEventListener("error", (event) => {
  if (reloadAfterStaleModuleError(event.error)) {
    event.preventDefault();
  }
});

window.addEventListener("unhandledrejection", (event) => {
  if (reloadAfterStaleModuleError(event.reason)) {
    event.preventDefault();
  }
});

function startWorkbench() {
  // Keep removing old page-controlling workers: their caches can serve stale UI.
  // The narrowly scoped push worker handles no fetches and is retained.
  if (
    "serviceWorker" in navigator &&
    typeof navigator.serviceWorker.getRegistrations === "function"
  ) {
    void navigator.serviceWorker
      .getRegistrations()
      .then(cleanupLegacyWorkers)
      .catch(() => {});
  }
  void useBrandingStore.getState().refreshBranding();
}

applyBrandingToDocument(DEFAULT_WEB_BRANDING);
applyTextScale(getStoredTextScale());
applyUiStylePrefs(getUiStylePrefs());

function renderApp() {
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <WebRoot
      pathname={window.location.pathname}
      onWorkbenchEntry={startWorkbench}
      loginLink={loginLink}
    />,
  );
}

void i18nReady
  .catch((error: unknown) => {
    console.error("Failed to load initial locale resources:", error);
  })
  .then(renderApp);
