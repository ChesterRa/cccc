import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { waitForNotificationPermission } from "../../../features/pushNotifications/permission";
import {
  bindSubscription,
  boundSubscriptionLevel,
  isBoundSubscription,
  existingPushSetup,
  findBrowserSubscription,
  preparePush,
  PUSH_STATUS_EVENT,
  pushSetupStatus,
  pushSupported,
  readPushConfig,
  removeSubscription,
  requestTestNotification,
  subscriptionKeyMatches,
  subscribeFromGesture,
  updateSubscriptionLevel,
  type BrowserSubscription,
  type PreparedPush,
  type PushNotificationLevel,
  type PushTestLocale,
} from "../../../features/pushNotifications/subscription";
import { SettingsPage } from "./SettingsKit";
import { PageSoundSection } from "./PageSoundSection";
import { primaryButtonClass, secondaryButtonClass } from "./types";

type Status =
  | "checking"
  | "enabled"
  | "blocked"
  | "disabled"
  | "unbound"
  | "keyMismatch"
  | "senderUnavailable"
  | "unknown"
  | "unsupported";

const bindingErrors: Record<string, string> = {
  push_unavailable: "serverUnavailable",
  push_sender_unavailable: "serverUnavailable",
  push_service_unsupported: "serviceUnsupported",
  push_subscription_invalid: "subscriptionInvalid",
  push_subscription_not_found: "subscriptionNotFound",
  push_key_mismatch: "keyMismatch",
  push_origin_invalid: "originInvalid",
  push_status_timeout: "statusTimeout",
  push_worker_timeout: "workerTimeout",
  permission_denied: "signedOut",
};

// What a test request that was not accepted means here, as keys under notifications.
const testErrors: Record<string, string> = {
  push_sender_elsewhere: "testElsewhere",
  push_sender_unavailable: "error.serverUnavailable",
  push_unavailable: "error.serverUnavailable",
  push_subscription_not_found: "error.subscriptionNotFound",
  push_origin_invalid: "error.originInvalid",
};

// The server tries a test this long after accepting it: "lock now" is true until then.
const TEST_DELAY_MS = 5000;
// After this long without a notification, say where to look; it is not a failure.
const TEST_HELP_DELAY_MS = 15000;

// What one test attempt said. `page` is the subscription this page showed when it was asked:
// once the page shows another one, or none, the note is not about it.
type TestNote = {
  page: string | null;
  kind: "accepted" | "waiting" | "help" | "cooldown" | "failed";
  key?: string;
  count?: number;
};

function testLocale(language: string | undefined): PushTestLocale {
  if (language?.startsWith("zh")) return "zh";
  if (language?.startsWith("ja")) return "ja";
  return "en";
}

const levelOptions: ReadonlyArray<{
  value: PushNotificationLevel;
  labelKey: string;
  descriptionKey: string;
}> = [
  {
    value: "all",
    labelKey: "notifications.level.all.label",
    descriptionKey: "notifications.level.all.description",
  },
  {
    value: "requests_only",
    labelKey: "notifications.level.requestsOnly.label",
    descriptionKey: "notifications.level.requestsOnly.description",
  },
];

export function NotificationsTab() {
  const { t, i18n } = useTranslation("settings");
  const [status, setStatus] = useState<Status>("checking");
  const [bound, setBound] = useState(false);
  const [level, setLevel] = useState<PushNotificationLevel>("all");
  const [browser, setBrowser] = useState<BrowserSubscription | null>(null);
  const [prepared, setPrepared] = useState<PreparedPush | null>(null);
  const [available, setAvailable] = useState<PreparedPush | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [showPermissionHint, setShowPermissionHint] = useState(false);
  const [sender, setSender] = useState<string | null>(null);
  const [test, setTest] = useState<TestNote | null>(null);
  const testTimersRef = useRef<number[]>([]);
  const busyRef = useRef(false);
  const mountedRef = useRef(true);
  const refreshVersionRef = useRef(0);
  const permissionWaitRef = useRef<AbortController | null>(null);
  const focusCheckingRef = useRef(false);
  const focusRecheckRef = useRef(false);

  // Other views, such as the offer on the messages page, follow every status
  // this tab settles on, including a permission the user just denied.
  useEffect(() => {
    if (status !== "checking") window.dispatchEvent(new Event(PUSH_STATUS_EVENT));
  }, [status]);

  const refresh = useCallback(async (): Promise<{
    matched: boolean;
    level: PushNotificationLevel;
    checkTimedOut?: boolean;
  }> => {
    const version = ++refreshVersionRef.current;
    const current = () => mountedRef.current && refreshVersionRef.current === version;
    if (!pushSupported()) {
      if (current()) {
        setLevel("all");
        setStatus("unsupported");
      }
      return { matched: false, level: "all" };
    }
    try {
      const local = await findBrowserSubscription();
      if (current()) setBrowser(local);
      const config = await readPushConfig();
      const needsReconnect =
        local && !subscriptionKeyMatches(local.subscription, config.vapid_public_key);
      const matches = !needsReconnect && (await isBoundSubscription(local, config));
      const nextLevel = matches ? await boundSubscriptionLevel(local, config) : "all";
      const ready = needsReconnect ? null : await existingPushSetup(config, local);
      if (current()) {
        // A definite answer replaces what an earlier attempt reported.
        setError("");
        setBound(matches);
        setLevel(nextLevel);
        setAvailable(ready);
        setSender(config.sender);
        setStatus(
          pushSetupStatus({
            permission: Notification.permission,
            sender: config.sender,
            needsReconnect: !!needsReconnect,
            bound: matches,
            hasSubscription: !!local,
          }),
        );
      }
      return { matched: current() && matches, level: nextLevel };
    } catch (cause) {
      const checkTimedOut = cause instanceof Error && cause.message === "push_status_timeout";
      if (current()) {
        setBound(false);
        setLevel("all");
        setAvailable(null);
        setStatus("unknown");
        if (checkTimedOut) setError("statusTimeout");
      }
      return { matched: false, level: "all", checkTimedOut };
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    void refresh();
    const onFocus = () => {
      if (busyRef.current) {
        if (focusCheckingRef.current) {
          refreshVersionRef.current += 1;
          focusRecheckRef.current = true;
        }
        return;
      }
      // Checked again quietly: the last status and its buttons stay, so
      // keyboard focus is kept and nothing is announced until it changes.
      busyRef.current = true;
      focusCheckingRef.current = true;
      setBusy(true);
      setPrepared(null);
      void (async () => {
        do {
          focusRecheckRef.current = false;
          await refresh();
        } while (mountedRef.current && focusRecheckRef.current);
      })().finally(() => {
        focusCheckingRef.current = false;
        busyRef.current = false;
        if (mountedRef.current) setBusy(false);
      });
    };
    const onVisibility = () => {
      if (document.visibilityState === "visible") onFocus();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      mountedRef.current = false;
      refreshVersionRef.current += 1;
      permissionWaitRef.current?.abort();
      testTimersRef.current.forEach((timer) => window.clearTimeout(timer));
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [refresh]);

  const enabledEndpoint = status === "enabled" ? (browser?.subscription.endpoint ?? null) : null;
  useEffect(() => {
    // A note belongs to the subscription the page showed: another one, or none, starts clean.
    testTimersRef.current.forEach((timer) => window.clearTimeout(timer));
    testTimersRef.current = [];
    setTest(null);
  }, [enabledEndpoint]);

  const start = () => {
    if (busyRef.current) return false;
    busyRef.current = true;
    refreshVersionRef.current += 1;
    setBusy(true);
    setError("");
    return true;
  };
  const finish = () => {
    busyRef.current = false;
    if (mountedRef.current) setBusy(false);
  };

  const beginEnable = () => {
    // Without permission granted, ask first even when the worker is ready.
    if (available && Notification.permission === "granted") {
      completeEnable(available);
      return;
    }
    if (!start()) return;
    // This call must run directly inside the user's click, including on iOS.
    let permission: Promise<NotificationPermission>;
    try {
      permission = Notification.requestPermission();
    } catch {
      setError("permission");
      finish();
      return;
    }
    const wait = new AbortController();
    permissionWaitRef.current = wait;
    void (async () => {
      try {
        const permissionResult = await waitForNotificationPermission(
          permission,
          wait.signal,
          () => setShowPermissionHint(true),
          () => {
            if (mountedRef.current && !busyRef.current && Notification.permission !== "default") {
              void refresh();
            }
          },
        );
        if (wait.signal.aborted) return;
        setShowPermissionHint(false);
        if (permissionResult === "timeout") {
          setError("permissionTimeout");
          return;
        }
        if (permissionResult !== "granted") {
          if (mountedRef.current) {
            if (permissionResult === "denied") setStatus("blocked");
            setError("permission");
          }
          return;
        }
        const result = await preparePush();
        if (mountedRef.current) setPrepared(result);
      } catch (cause) {
        const code = cause instanceof Error ? cause.message : "";
        if (mountedRef.current) setError(bindingErrors[code] || "prepare");
      } finally {
        permissionWaitRef.current = null;
        finish();
      }
    })();
  };

  const completeEnable = (setup: PreparedPush | null = prepared) => {
    if (!setup || !start()) return;
    // No awaited work before subscribe: some browsers require a fresh gesture.
    let subscription: Promise<PushSubscription>;
    try {
      subscription = subscribeFromGesture(setup);
    } catch {
      setError("subscribe");
      finish();
      return;
    }
    void (async () => {
      try {
        const made = await subscription;
        await bindSubscription(made);
        const { matched: confirmed, checkTimedOut } = await refresh();
        if (mountedRef.current) {
          setPrepared(null);
          if (!confirmed && !checkTimedOut) setError("verify");
        }
      } catch (cause) {
        const code = cause instanceof Error ? cause.message : "";
        if (code === "push_subscribe_timeout") {
          if (mountedRef.current) setError("subscribeTimeout");
          return;
        }
        // A lost response may mean the server did save it. Check before retrying;
        // never remove an existing browser subscription on an uncertain result.
        const { matched: confirmed, checkTimedOut } = await refresh();
        if (mountedRef.current) {
          if (confirmed) setPrepared(null);
          else if (!checkTimedOut) {
            setError(bindingErrors[code] || "subscribe");
          }
        }
      } finally {
        finish();
      }
    })();
  };

  const changeLevel = (nextLevel: PushNotificationLevel) => {
    if (nextLevel === level || !browser || !start()) return;
    const endpoint = browser.subscription.endpoint;
    void (async () => {
      try {
        const updated = await updateSubscriptionLevel(endpoint, nextLevel);
        if (mountedRef.current) setLevel(updated);
      } catch (cause) {
        const result = await refresh();
        if (mountedRef.current && !(result.matched && result.level === nextLevel)) {
          const code = cause instanceof Error ? cause.message : "";
          setError(bindingErrors[code] || "updateLevel");
        }
      } finally {
        finish();
      }
    })();
  };

  const remove = (entry: BrowserSubscription) => {
    if (!start()) return;
    void (async () => {
      try {
        await removeSubscription(entry);
        await refresh();
        if (mountedRef.current) setPrepared(null);
      } catch {
        await refresh();
        if (mountedRef.current) setError("disable");
      } finally {
        finish();
      }
    })();
  };

  const clearTest = () => {
    testTimersRef.current.forEach((timer) => window.clearTimeout(timer));
    testTimersRef.current = [];
    setTest(null);
  };
  // Move this attempt's note on at a deadline, unless another attempt took over.
  const testLater = (ms: number, from: TestNote, to: TestNote | null) => {
    const timer = window.setTimeout(() => {
      if (mountedRef.current) setTest((note) => (note === from ? to : note));
    }, ms);
    testTimersRef.current.push(timer);
  };

  const sendTest = () => {
    if (!start()) return;
    clearTest();
    const page = browser?.subscription.endpoint ?? null;
    void (async () => {
      const show = (note: Omit<TestNote, "page">) => {
        const next = { ...note, page };
        if (mountedRef.current) setTest(next);
        return next;
      };
      try {
        // The subscription this browser has now, not the one read when the page opened.
        const current = await findBrowserSubscription();
        if (!current) {
          show({ kind: "failed", key: "error.subscriptionNotFound" });
          return;
        }
        const result = await requestTestNotification(
          current.subscription.endpoint,
          testLocale(i18n.resolvedLanguage),
        );
        if (!mountedRef.current) return;
        if (result.accepted) {
          const accepted = show({ kind: "accepted" });
          const waitingNote = { kind: "waiting" as const, page };
          testLater(TEST_DELAY_MS, accepted, waitingNote);
          testLater(TEST_HELP_DELAY_MS, waitingNote, { kind: "help", page });
        } else if (result.code === "push_test_cooldown") {
          const seconds = result.retryAfterSeconds ?? 30;
          testLater(seconds * 1000, show({ kind: "cooldown", count: seconds }), null);
        } else {
          show({ kind: "failed", key: testErrors[result.code] ?? "testUnknown" });
        }
      } catch {
        show({ kind: "failed", key: "testUnknown" });
      } finally {
        finish();
      }
    })();
  };

  const retry = () => {
    if (!start()) return;
    void refresh().finally(finish);
  };

  // A busy button stays focusable: a disabled one loses keyboard focus to the
  // page in browsers. Its action waits, as start() refuses while busy.
  const waiting = "aria-disabled:cursor-not-allowed aria-disabled:opacity-50";
  // subscribe() hands back whatever subscription this browser profile has,
  // which another tab or account may have made: one not bound to this
  // account is never assumed to be this page's.
  const unbound = browser && !bound;
  const testable = status === "enabled" && !!browser;
  // Another Web process sends this browser's notifications; only it can send a test.
  const testElsewhere = testable && sender === "elsewhere";
  const browserEndpoint = browser?.subscription.endpoint ?? null;
  const testNote = testable && test?.page === browserEndpoint ? test : null;
  const finishing = prepared && status !== "enabled";
  // One button carries the next step, so keyboard focus stays on it as
  // Enable becomes Finish enabling and then Disable.
  const next = finishing
    ? { label: t("notifications.finish"), run: () => completeEnable(), primary: true }
    : status === "disabled" || status === "unbound"
      ? { label: t("notifications.enable"), run: beginEnable, primary: true }
      : (status === "enabled" ||
            ((status === "blocked" || status === "senderUnavailable") && bound)) &&
          browser
        ? { label: t("notifications.disable"), run: () => remove(browser), primary: false }
        : null;

  return (
    <SettingsPage title={t("notifications.title")} description={t("notifications.description")}>
      <section className="space-y-3 border-t border-[var(--glass-border-subtle)] pt-4">
        <p role="status" className="text-sm text-[var(--color-text-secondary)]">
          {showPermissionHint
            ? t("notifications.permissionHint")
            : finishing && !error
              ? t("notifications.ready")
              : t(`notifications.status.${status}`)}
        </p>
        {error && (
          <p role="alert" className="text-sm text-[var(--color-accent-danger)]">
            {t(`notifications.error.${error}`)}
          </p>
        )}
        {next?.primary && (
          <p className="text-xs leading-5 text-[var(--color-text-muted)]">
            {t("notifications.enableHint")}
          </p>
        )}
        <div className="flex flex-wrap gap-2">
          {next && (
            <button
              type="button"
              className={`${next.primary ? primaryButtonClass() : secondaryButtonClass()} ${waiting}`}
              aria-disabled={busy || undefined}
              onClick={next.run}
            >
              {next.label}
            </button>
          )}
          {testable && !testElsewhere && (
            <button
              type="button"
              className={`${secondaryButtonClass()} ${waiting}`}
              aria-disabled={busy || undefined}
              onClick={sendTest}
            >
              {t("notifications.test")}
            </button>
          )}
          {unbound && status !== "checking" && (
            <button
              type="button"
              className={`${secondaryButtonClass()} ${waiting}`}
              aria-disabled={busy || undefined}
              onClick={() => remove(browser)}
            >
              {t("notifications.removeSaved")}
            </button>
          )}
          {(status === "unknown" || status === "senderUnavailable") && (
            <button
              type="button"
              className={`${secondaryButtonClass()} ${waiting}`}
              aria-disabled={busy || undefined}
              onClick={retry}
            >
              {t("notifications.retry")}
            </button>
          )}
        </div>
        {unbound && status !== "checking" && (
          <p className="text-sm text-[var(--color-text-secondary)]">
            {t("notifications.removeSavedHelp")}
          </p>
        )}
        {testElsewhere && (
          <p className="text-sm text-[var(--color-text-secondary)]">
            {t("notifications.testElsewhere")}
          </p>
        )}
        {testable &&
          !testElsewhere && (
            // Mounted with the button, so a screen reader hears what the test did.
            <div role="status" className="space-y-1 text-sm text-[var(--color-text-secondary)]">
              {testNote?.kind === "accepted" && <p>{t("notifications.testAccepted")}</p>}
              {testNote?.kind === "help" && (
                <p className="text-xs leading-5 text-[var(--color-text-muted)]">
                  {t("notifications.testHelp")}
                </p>
              )}
              {testNote?.kind === "cooldown" && (
                <p>{t("notifications.testCooldown", { count: testNote.count })}</p>
              )}
            </div>
          )}
        {testNote?.kind === "failed" && (
          <p role="alert" className="text-sm text-[var(--color-accent-danger)]">
            {t(`notifications.${testNote.key}`)}
          </p>
        )}
      </section>
      {status === "enabled" && browser && (
        <fieldset className="space-y-2 border-t border-[var(--glass-border-subtle)] pt-4">
          <legend className="text-sm font-medium">{t("notifications.level.label")}</legend>
          {levelOptions.map((option) => (
            <label
              key={option.value}
              className={`flex items-start gap-2 text-xs leading-5 ${
                busy ? "cursor-not-allowed opacity-50" : "cursor-pointer"
              }`}
            >
              <input
                type="radio"
                name="push-notification-level"
                value={option.value}
                checked={level === option.value}
                aria-disabled={busy || undefined}
                onChange={() => changeLevel(option.value)}
                className="mt-1 shrink-0"
              />
              <span className="min-w-0">
                <span className="block font-medium text-[var(--color-text-primary)]">
                  {t(option.labelKey)}
                </span>
                <span className="block text-[var(--color-text-muted)]">
                  {t(option.descriptionKey)}
                </span>
              </span>
            </label>
          ))}
          <p className="text-xs leading-5 text-[var(--color-text-muted)]">
            {t("notifications.level.help")}
          </p>
        </fieldset>
      )}
      <PageSoundSection />
    </SettingsPage>
  );
}
