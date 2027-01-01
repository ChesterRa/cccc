import { useEffect, useRef, useState } from "react";
import App from "./App";
import { AuthGate } from "./components/AuthGate";
import { PendingPageWorkUnloadGuard } from "./components/app/PendingPageWorkUnloadGuard";
import { ConnectEmbeddedApp } from "./features/connect/ConnectEmbeddedApp";
import { isConnectFramePath } from "./features/connect/protocol";
import { LoginLinkConfirm } from "./features/loginLink/LoginLinkConfirm";
import { takeLoginLink, type LoginLink } from "./features/loginLink/loginLink";

type ShownLoginLink = { link: LoginLink; seq: number };

export function WebRoot({
  pathname,
  onWorkbenchEntry,
  loginLink = null,
}: {
  pathname: string;
  onWorkbenchEntry?: () => void;
  loginLink?: LoginLink | null;
}) {
  const connectFrame = isConnectFramePath(pathname);
  const initialized = useRef(false);
  const seq = useRef(0);
  const [shownLink, setShownLink] = useState<ShownLoginLink | null>(() =>
    !connectFrame && loginLink ? { link: loginLink, seq: 0 } : null,
  );
  // A link that opened this page comes before sign-in; one that arrives later covers the app.
  const [appOpen, setAppOpen] = useState(() => shownLink === null);

  useEffect(() => {
    if (!initialized.current) {
      initialized.current = true;
      onWorkbenchEntry?.();
    }
  }, [onWorkbenchEntry]);

  useEffect(() => {
    if (connectFrame) return;
    const takeArrivingLink = () => {
      const link = takeLoginLink();
      if (link) setShownLink({ link, seq: ++seq.current });
    };
    window.addEventListener("hashchange", takeArrivingLink);
    return () => window.removeEventListener("hashchange", takeArrivingLink);
  }, [connectFrame]);

  const dismissLink = () => {
    setShownLink(null);
    setAppOpen(true);
  };
  const reloadSignedIn = () => {
    // If a prompt about unsent work keeps this page, the app stays usable under the new cookie.
    if (appOpen) setShownLink(null);
    // Load the address without its fragment, in case the code could not be removed from it.
    window.location.replace(`${window.location.pathname}${window.location.search}`);
  };

  return (
    <>
      <PendingPageWorkUnloadGuard />
      {connectFrame ? (
        <ConnectEmbeddedApp />
      ) : (
        <>
          {appOpen ? (
            <AuthGate>
              <App />
            </AuthGate>
          ) : null}
          {shownLink ? (
            <LoginLinkConfirm
              key={shownLink.seq}
              link={shownLink.link}
              onDismiss={dismissLink}
              onSignedIn={reloadSignedIn}
            />
          ) : null}
        </>
      )}
    </>
  );
}
