type PermissionResult = NotificationPermission | "timeout" | "cancelled";

const PERMISSION_HINT_DELAY_MS = 4000;
const PERMISSION_TIMEOUT_MS = 30000;

/**
 * Permission prompts belong to the browser. Stop waiting locally even when
 * the browser leaves the prompt or its Promise open.
 */
export function waitForNotificationPermission(
  request: Promise<NotificationPermission>,
  signal: AbortSignal,
  onSlow: () => void,
  onLateDecision: () => void,
): Promise<PermissionResult> {
  return new Promise((resolve) => {
    let outcome: PermissionResult | undefined;
    let permission: PermissionStatus | undefined;
    const finish = (result: PermissionResult) => {
      if (outcome !== undefined) return;
      outcome = result;
      window.clearTimeout(hintTimer);
      window.clearTimeout(deadline);
      signal.removeEventListener("abort", cancel);
      window.removeEventListener("focus", check);
      document.removeEventListener("visibilitychange", onVisibility);
      permission?.removeEventListener("change", check);
      resolve(result);
    };
    const cancel = () => finish("cancelled");
    const check = () => {
      const current = Notification.permission;
      if (current !== "default") {
        finish(current);
      } else if (permission && permission.state !== "prompt") {
        finish(permission.state);
      }
    };
    const onVisibility = () => {
      if (document.visibilityState === "visible") check();
    };
    const hintTimer = window.setTimeout(onSlow, PERMISSION_HINT_DELAY_MS);
    const deadline = window.setTimeout(() => finish("timeout"), PERMISSION_TIMEOUT_MS);

    request.then(
      (result) => {
        if (outcome === "timeout") onLateDecision();
        else finish(result);
      },
      () => finish("default"),
    );
    if (signal.aborted) {
      cancel();
      return;
    }
    signal.addEventListener("abort", cancel, { once: true });
    window.addEventListener("focus", check);
    document.addEventListener("visibilitychange", onVisibility);
    check();

    // Unsupported or slow Permissions API queries must never delay the
    // original browser request, the focus check, or the deadline.
    void Promise.resolve()
      .then(() => navigator.permissions?.query({ name: "notifications" }))
      .then(
        (status) => {
          if (!status || outcome !== undefined) return;
          permission = status;
          permission.addEventListener("change", check);
          check();
        },
        () => undefined,
      );
  });
}
