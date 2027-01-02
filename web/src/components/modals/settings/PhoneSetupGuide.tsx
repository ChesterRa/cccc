import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { Trans, useTranslation } from "react-i18next";

import * as api from "../../../services/api";
import type { PhoneEntry } from "../../../types";
import { copyTextToClipboard } from "../../../utils/copy";
import { SegmentedChoice } from "../../ui/segmented-choice";
import { QrCode } from "./QrCode";
import {
  chosenPhoneEntry,
  entryLacksPush,
  phoneEntryReasonKey,
  type ActivePhoneRoute,
  type PhoneRoute,
} from "./phoneSetupModel";
import {
  membershipAdminWebUrl,
  membershipPanelKind,
  membershipPublicAddress,
  type MembershipState,
} from "./reachMembershipModel";
import { secondaryButtonClass } from "./types";

const ROUTES: PhoneRoute[] = ["lan", "tailscale", "away"];
const WSL_GUIDE = "https://chesterra.github.io/cccc/guide/web-ui#wsl-networking";
const ROUTE_LABEL: Record<PhoneRoute, string> = {
  lan: "routeLan",
  tailscale: "routeTailscale",
  away: "routeRemote",
};

type EntriesRead =
  | { key: string; status: "loading" }
  | { key: string; status: "ready"; entries: PhoneEntry[]; reason: string | null }
  | { key: string; status: "failed" };

interface PhoneSetupGuideProps {
  sectionRef?: RefObject<HTMLElement | null>;
  isActive: boolean;
  active: ActivePhoneRoute | null;
  /** Changes whenever the saved or running listener changes, so the addresses are read again. */
  listenerKey: string;
  applySupported: boolean;
  webPort: string;
  membership: MembershipState | null;
  membershipBusy: boolean;
  groupTitle: string;
  onCreateGroupToken: (() => void) | null;
  onCreateWebLogin: () => Promise<string>;
  onSetUpRoute: (route: PhoneRoute) => void;
  onCopied: () => void;
  onCopyFailed: () => void;
}

function Step({ n, title, children }: { n: number; title: string; children: ReactNode }) {
  return (
    <li className="flex gap-3">
      <span
        aria-hidden="true"
        className="flex size-6 shrink-0 items-center justify-center rounded-md border border-[var(--glass-border-subtle)] text-xs text-[var(--color-text-secondary)]"
      >
        {n}
      </span>
      <div className="min-w-0 flex-1">
        <h5 className="text-sm font-medium leading-6 text-[var(--color-text-primary)]">{title}</h5>
        <div className="mt-2 space-y-3">{children}</div>
      </div>
    </li>
  );
}

function Help({ children, tone }: { children: ReactNode; tone?: "warning" }) {
  return tone === "warning" ? (
    <p
      data-status-tone="warning"
      className="max-w-3xl text-xs leading-5 text-amber-700 dark:text-amber-300"
    >
      {children}
    </p>
  ) : (
    <p className="max-w-3xl text-xs leading-5 text-[var(--color-text-muted)]">{children}</p>
  );
}

/** Everything a person needs to use CCCC from a phone, in the order they do it. */
export function PhoneSetupGuide({
  sectionRef,
  isActive,
  active,
  listenerKey,
  applySupported,
  webPort,
  membership,
  membershipBusy,
  groupTitle,
  onCreateGroupToken,
  onCreateWebLogin,
  onSetUpRoute,
  onCopied,
  onCopyFailed,
}: PhoneSetupGuideProps) {
  const { t } = useTranslation("settings");
  const [picked, setPicked] = useState<PhoneRoute | null>(null);
  const [read, setRead] = useState<EntriesRead | null>(null);
  const [chosenUrl, setChosenUrl] = useState<string | null>(null);
  // Which address was copied, not only that one was: the label must match what the clipboard holds.
  const [copied, setCopied] = useState<string | null>(null);
  const [webLoginBusy, setWebLoginBusy] = useState(false);
  const copiedTimer = useRef(0);

  const route = picked ?? active?.route ?? null;
  const routeIsOn = Boolean(active && route === active.route);
  const readsListener = isActive && routeIsOn && active?.via === "listener";
  const readKey = `${active?.route ?? ""}|${listenerKey}`;

  useEffect(() => {
    if (!readsListener) return;
    const controller = new AbortController();
    setRead({ key: readKey, status: "loading" });
    void api
      .fetchPhoneEntries(controller.signal)
      .then((resp) => {
        if (controller.signal.aborted) return;
        const diagnostics = resp.ok ? resp.result?.remote_access?.diagnostics : null;
        if (!diagnostics || !Array.isArray(diagnostics.phone_entries)) {
          setRead({ key: readKey, status: "failed" });
          return;
        }
        setRead({
          key: readKey,
          status: "ready",
          entries: diagnostics.phone_entries.filter((entry) => typeof entry?.url === "string"),
          reason: diagnostics.phone_entry_reason ?? null,
        });
      })
      .catch(() => {
        if (!controller.signal.aborted) setRead({ key: readKey, status: "failed" });
      });
    return () => controller.abort();
  }, [readKey, readsListener]);

  useEffect(() => () => window.clearTimeout(copiedTimer.current), []);

  const markCopied = (id: string) => {
    setCopied(id);
    window.clearTimeout(copiedTimer.current);
    copiedTimer.current = window.setTimeout(() => setCopied(null), 1500);
    onCopied();
  };

  const copyEntry = async (url: string) => {
    if (await copyTextToClipboard(url)) markCopied(`entry:${url}`);
    else onCopyFailed();
  };

  const reachKind = membership ? membershipPanelKind(membership) : null;
  const reachOnline = reachKind === "online";
  const adminWebUrl = membershipAdminWebUrl(membership);
  // The one-time link signs in at Remote Access's address, so it is offered only while that
  // is the address in step 2: a page opened at another address would stay signed out.
  const adminLinkReady =
    route === "away" &&
    active?.via === "reach" &&
    routeIsOn &&
    reachOnline &&
    !!adminWebUrl &&
    !!membershipPublicAddress(membership);

  const copyAdminLink = async () => {
    if (webLoginBusy) return;
    setWebLoginBusy(true);
    try {
      const url = await onCreateWebLogin();
      if (!url) return;
      if (await copyTextToClipboard(url)) markCopied("admin");
      else onCopyFailed();
    } finally {
      setWebLoginBusy(false);
    }
  };

  // Only an answer for the listener as it is now; an old one must never show its addresses.
  const current = read && read.key === readKey ? read : null;
  let entry: PhoneEntry | null = null;
  let addressBody: ReactNode;
  if (!route) {
    addressBody = <Help>{t("webAccess.phoneGuide.routePrompt")}</Help>;
  } else if (!routeIsOn) {
    addressBody = (
      <button
        type="button"
        onClick={() => onSetUpRoute(route)}
        className={secondaryButtonClass("sm")}
        data-phone-guide-set-up
      >
        {t("webAccess.phoneGuide.routeOff")}
      </button>
    );
  } else if (active?.via === "reach") {
    const publicAddress = membershipPublicAddress(membership);
    if (publicAddress) {
      entry = { url: publicAddress, interface: null };
    } else if (!membership) {
      addressBody = (
        <Help>{membershipBusy ? t("common:loading") : t("webAccess.phoneGuide.entry.failed")}</Help>
      );
    } else {
      addressBody = (
        <Help>
          {reachOnline
            ? t("webAccess.reach.publicAddressMissing")
            : t("webAccess.phoneGuide.entry.remoteOffline")}
        </Help>
      );
    }
  } else if (!current || current.status === "loading") {
    addressBody = <Help>{t("common:loading")}</Help>;
  } else if (current.status === "failed") {
    addressBody = <Help>{t("webAccess.phoneGuide.entry.failed")}</Help>;
  } else if (
    current.entries.length === 0 &&
    phoneEntryReasonKey(current.reason, applySupported) === "wsl"
  ) {
    addressBody = (
      <Help>
        <Trans
          i18nKey="webAccess.phoneGuide.entry.wsl"
          ns="settings"
          components={[
            <a
              key="guide"
              href={WSL_GUIDE}
              target="_blank"
              rel="noreferrer"
              className="underline underline-offset-2"
            />,
          ]}
        />
      </Help>
    );
  } else if (current.entries.length === 0) {
    addressBody = (
      <Help>
        {t(`webAccess.phoneGuide.entry.${phoneEntryReasonKey(current.reason, applySupported)}`, {
          port: webPort,
        })}
      </Help>
    );
  } else {
    entry = chosenPhoneEntry(current.entries, chosenUrl);
    if (current.entries.length > 1) {
      addressBody = (
        <fieldset className="space-y-2">
          <legend className="max-w-3xl text-xs leading-5 text-[var(--color-text-muted)]">
            {t("webAccess.phoneGuide.entry.pickOne")}
          </legend>
          {current.entries.map((item) => (
            <label key={item.url} className="flex min-w-0 items-center gap-2 text-xs">
              <input
                type="radio"
                name="phone-entry"
                value={item.url}
                checked={entry?.url === item.url}
                onChange={() => setChosenUrl(item.url)}
              />
              <span className="shrink-0 text-[var(--color-text-secondary)]">
                {item.interface || "—"}
              </span>
              <code className="min-w-0 break-all font-mono text-[var(--color-text-primary)]">
                {item.url}
              </code>
            </label>
          ))}
        </fieldset>
      );
    }
  }

  const entryCard = entry ? (
    <div className="flex flex-wrap items-center gap-4" data-phone-guide-entry>
      <div className="hidden sm:block">
        <QrCode
          value={entry.url}
          alt={t("webAccess.reach.phoneQrAlt")}
          loadingLabel={t("webAccess.reach.phoneQrLoading")}
          errorLabel={t("webAccess.reach.phoneQrFailed")}
          sizeClass="h-32 w-32 shrink-0"
        />
      </div>
      <div className="min-w-0 flex-1 basis-64 space-y-2">
        <code className="block break-all font-mono text-xs text-[var(--color-text-primary)]">
          {entry.url}
        </code>
        <button
          type="button"
          onClick={() => void copyEntry(entry.url)}
          className={secondaryButtonClass("sm")}
        >
          {copied === `entry:${entry.url}`
            ? t("webAccess.reach.copied")
            : t("webAccess.reach.copy")}
        </button>
        {/* Narrow screens show no code, so they get no note about it either. */}
        <div className="hidden sm:block">
          <Help>{t("webAccess.phoneGuide.qrOnlyAddress")}</Help>
        </div>
      </div>
    </div>
  ) : null;

  // Same Wi-Fi and Tailscale are plain http whatever the address; a public URL typed by hand
  // may be too, and then the way out is https, not another route.
  const noPushKey =
    route === "lan" || route === "tailscale"
      ? "webAccess.phoneGuide.httpNoPush"
      : entry && entryLacksPush(entry.url)
        ? "webAccess.phoneGuide.httpNoPushUrl"
        : null;

  return (
    <section ref={sectionRef} data-phone-guide className="min-w-0 [overflow-wrap:anywhere]">
      <div className="border-b border-[var(--glass-border-subtle)] pb-3">
        <h4 className="text-sm font-semibold text-[var(--color-text-primary)]">
          {t("webAccess.phoneGuide.title")}
        </h4>
      </div>
      <ol className="space-y-5 py-4">
        <Step n={1} title={t("webAccess.phoneGuide.step1")}>
          <SegmentedChoice<PhoneRoute | "">
            kind="value"
            fill={false}
            ariaLabel={t("webAccess.phoneGuide.step1")}
            value={route ?? ""}
            onChange={(value) => {
              if (value) setPicked(value);
            }}
            options={ROUTES.map((item) => ({
              value: item,
              label: t(`webAccess.phoneGuide.${ROUTE_LABEL[item]}`),
            }))}
          />
          {route ? (
            <Help>
              {t(
                route === "away" && routeIsOn && active?.via === "listener"
                  ? "webAccess.phoneGuide.routeUrlHelp"
                  : `webAccess.phoneGuide.${ROUTE_LABEL[route]}Help`,
              )}
            </Help>
          ) : null}
        </Step>

        <Step n={2} title={t("webAccess.phoneGuide.step2")}>
          {addressBody}
          {entryCard}
        </Step>

        <Step n={3} title={t("webAccess.phoneGuide.step3")}>
          {onCreateGroupToken ? (
            <div className="flex flex-wrap items-start justify-between gap-3 rounded-lg border border-[var(--glass-border-subtle)] p-3">
              <div className="min-w-0 flex-1 basis-64">
                <div className="text-sm font-medium text-[var(--color-text-primary)]">
                  {t("webAccess.phoneGuide.scopedTitle", { group: groupTitle })}
                </div>
                <Help>{t("webAccess.phoneGuide.scopedHelp")}</Help>
              </div>
              <button
                type="button"
                onClick={onCreateGroupToken}
                className={`${secondaryButtonClass("sm")} shrink-0`}
              >
                {t("webAccess.phoneGuide.scopedAction")}
              </button>
            </div>
          ) : null}
          {adminLinkReady ? (
            <div className="flex flex-wrap items-start justify-between gap-3 rounded-lg border border-[var(--glass-border-subtle)] p-3">
              <div className="min-w-0 flex-1 basis-64">
                <div className="text-sm font-medium text-[var(--color-text-primary)]">
                  {t("webAccess.phoneGuide.adminTitle")}
                </div>
                <Help>{t("webAccess.phoneGuide.adminHelp")}</Help>
              </div>
              <button
                type="button"
                onClick={() => void copyAdminLink()}
                disabled={webLoginBusy}
                className={`${secondaryButtonClass("sm")} shrink-0`}
              >
                {copied === "admin"
                  ? t("webAccess.reach.copied")
                  : t("webAccess.reach.copyAdminLink")}
              </button>
            </div>
          ) : null}
          {/* With an address in step 2 the connection is on: the way left is a token. */}
          {!onCreateGroupToken && !adminLinkReady ? (
            <Help>
              {t(
                entry ? "webAccess.phoneGuide.signInWithToken" : "webAccess.phoneGuide.signInLater",
              )}
            </Help>
          ) : null}
        </Step>

        <Step n={4} title={t("webAccess.phoneGuide.step4")}>
          {noPushKey ? (
            <Help tone="warning">{t(noPushKey)}</Help>
          ) : (
            <>
              <Help>{t("webAccess.phoneGuide.iphoneFirst")}</Help>
              <Help>{t("webAccess.phoneGuide.testSteps")}</Help>
            </>
          )}
        </Step>
      </ol>
    </section>
  );
}
