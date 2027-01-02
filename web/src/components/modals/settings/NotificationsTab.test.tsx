// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { NotificationsTab } from "./NotificationsTab";
import * as push from "../../../features/pushNotifications/subscription";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: { count?: number }) =>
      values?.count === undefined ? key : `${key}:${values.count}`,
    i18n: { language: "ja", resolvedLanguage: "ja" },
  }),
}));
// These tests cover system notifications; Sound alerts have their own tests.
vi.mock("./PageSoundSection", () => ({ PageSoundSection: () => null }));
vi.mock("../../../features/pushNotifications/subscription", async (importOriginal) => ({
  // The status table itself is pure; the tab is tested through it.
  PUSH_STATUS_EVENT: (await importOriginal<typeof push>()).PUSH_STATUS_EVENT,
  pushSetupStatus: (await importOriginal<typeof push>()).pushSetupStatus,
  pushSupported: vi.fn(),
  findBrowserSubscription: vi.fn(),
  readPushConfig: vi.fn(),
  isBoundSubscription: vi.fn(),
  boundSubscriptionLevel: vi.fn(),
  existingPushSetup: vi.fn(),
  preparePush: vi.fn(),
  subscribeFromGesture: vi.fn(),
  bindSubscription: vi.fn(),
  updateSubscriptionLevel: vi.fn(),
  removeSubscription: vi.fn(),
  requestTestNotification: vi.fn(),
  subscriptionKeyMatches: vi.fn(),
}));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const requestPermission = vi.fn();
const subscription = { endpoint: "https://push.example/sub" } as PushSubscription;
const entry = { subscription } as push.BrowserSubscription;
const prepared = { manager: {} } as push.PreparedPush;
let bound: push.BrowserSubscription | null;
const originalPermissions = Object.getOwnPropertyDescriptor(navigator, "permissions");

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.clearAllMocks();
  vi.stubGlobal("Notification", { permission: "default", requestPermission });
  Object.defineProperty(navigator, "permissions", { configurable: true, value: undefined });
  requestPermission.mockResolvedValue("granted");
  bound = null;
  vi.mocked(push.pushSupported).mockReturnValue(true);
  vi.mocked(push.findBrowserSubscription).mockImplementation(async () => bound);
  vi.mocked(push.readPushConfig).mockResolvedValue({
    vapid_public_key: "fixture",
    subscriptions: [],
    sender: "here",
  });
  vi.mocked(push.isBoundSubscription).mockImplementation(async () => Boolean(bound));
  vi.mocked(push.boundSubscriptionLevel).mockResolvedValue("all");
  vi.mocked(push.updateSubscriptionLevel).mockImplementation(async (_endpoint, level) => level);
  vi.mocked(push.subscriptionKeyMatches).mockReturnValue(true);
  vi.mocked(push.existingPushSetup).mockResolvedValue(null);
  vi.mocked(push.preparePush).mockResolvedValue(prepared);
  vi.mocked(push.subscribeFromGesture).mockResolvedValue(subscription);
  vi.mocked(push.bindSubscription).mockImplementation(async () => {
    bound = entry;
    vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  });
  vi.mocked(push.removeSubscription).mockImplementation(async () => {
    bound = null;
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => root.render(<NotificationsTab />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  if (originalPermissions) Object.defineProperty(navigator, "permissions", originalPermissions);
  else Reflect.deleteProperty(navigator, "permissions");
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const status = () => host.querySelector('[role="status"]')?.textContent;
const alert = () => host.querySelector('[role="alert"]')?.textContent;
function button(label: string): HTMLButtonElement {
  const result = [...host.querySelectorAll("button")].find((item) => item.textContent === label);
  if (!result) throw new Error(`Missing button ${label}`);
  return result;
}

it("requires an explicit gesture for permission and another for subscription", async () => {
  expect(status()).toBe("notifications.status.disabled");
  expect(requestPermission).not.toHaveBeenCalled();
  expect(push.preparePush).not.toHaveBeenCalled();
  await act(async () => {
    button("notifications.enable").click();
    expect(requestPermission).toHaveBeenCalledOnce();
  });
  expect(push.preparePush).toHaveBeenCalledOnce();
  expect(push.subscribeFromGesture).not.toHaveBeenCalled();
  await act(async () => {
    button("notifications.finish").click();
    expect(push.subscribeFromGesture).toHaveBeenCalledExactlyOnceWith(prepared);
  });
  expect(push.bindSubscription).toHaveBeenCalledExactlyOnceWith(subscription);
  expect(status()).toBe("notifications.status.enabled");
  await act(async () => button("notifications.disable").click());
  expect(push.removeSubscription).toHaveBeenCalledExactlyOnceWith(entry);
  expect(status()).toBe("notifications.status.disabled");
});

it("continues when permission changes even if the browser never resolves the prompt", async () => {
  requestPermission.mockReturnValue(new Promise<NotificationPermission>(() => {}));
  const permission = Object.assign(new EventTarget(), { state: "prompt" as PermissionState });
  Object.defineProperty(navigator, "permissions", {
    configurable: true,
    value: { query: vi.fn().mockResolvedValue(permission) },
  });

  const enable = button("notifications.enable");
  await act(async () => enable.click());
  expect(enable.getAttribute("aria-disabled")).toBe("true");
  expect(push.preparePush).not.toHaveBeenCalled();

  await act(async () => {
    permission.state = "granted";
    permission.dispatchEvent(new Event("change"));
  });
  expect(push.preparePush).toHaveBeenCalledOnce();
  expect(button("notifications.finish")).toBe(enable);
  expect(enable.hasAttribute("aria-disabled")).toBe(false);
  expect(push.subscribeFromGesture).not.toHaveBeenCalled();
});

it("checks the browser permission again on focus when Permissions API is unavailable", async () => {
  requestPermission.mockReturnValue(new Promise<NotificationPermission>(() => {}));
  await act(async () => button("notifications.enable").click());

  vi.stubGlobal("Notification", { permission: "denied", requestPermission });
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(status()).toBe("notifications.status.blocked");
  expect(alert()).toBe("notifications.error.permission");
  expect(push.preparePush).not.toHaveBeenCalled();
});

it("gives a hint, ends the wait, and only checks status after a late browser decision", async () => {
  vi.useFakeTimers();
  let allow!: (result: NotificationPermission) => void;
  requestPermission.mockReturnValue(new Promise((resolve) => (allow = resolve)));
  const enable = button("notifications.enable");
  await act(async () => enable.click());
  await act(async () => vi.advanceTimersByTimeAsync(4000));
  expect(status()).toBe("notifications.permissionHint");
  expect(enable.getAttribute("aria-disabled")).toBe("true");
  await act(async () => vi.advanceTimersByTimeAsync(26000));
  expect(alert()).toBe("notifications.error.permissionTimeout");
  expect(enable.hasAttribute("aria-disabled")).toBe(false);

  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => allow("granted"));
  expect(push.preparePush).not.toHaveBeenCalled();
  expect(push.bindSubscription).not.toHaveBeenCalled();
  expect(button("notifications.enable")).toBe(enable);
  expect(enable.hasAttribute("aria-disabled")).toBe(false);

  requestPermission.mockResolvedValue("granted");
  await act(async () => enable.click());
  expect(push.preparePush).toHaveBeenCalledOnce();
  expect(button("notifications.finish")).toBe(enable);
});

it("discards the old permission request when settings is closed and reopened", async () => {
  vi.useFakeTimers();
  let allow!: (result: NotificationPermission) => void;
  requestPermission.mockReturnValue(new Promise((resolve) => (allow = resolve)));
  await act(async () => button("notifications.enable").click());
  await act(async () => vi.advanceTimersByTimeAsync(4000));
  expect(status()).toBe("notifications.permissionHint");

  vi.stubGlobal("Notification", { permission: "denied", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.blocked");
  vi.mocked(push.readPushConfig).mockClear();

  await act(async () => allow("granted"));
  await act(async () => vi.advanceTimersByTimeAsync(30000));
  expect(status()).toBe("notifications.status.blocked");
  expect(push.readPushConfig).not.toHaveBeenCalled();
  expect(push.preparePush).not.toHaveBeenCalled();
});

it("offers retry when browser registration times out after permission was granted", async () => {
  vi.mocked(push.preparePush).mockRejectedValueOnce(new Error("push_worker_timeout"));
  const enable = button("notifications.enable");
  await act(async () => enable.click());
  expect(alert()).toBe("notifications.error.workerTimeout");
  expect(enable.hasAttribute("aria-disabled")).toBe(false);
  await act(async () => enable.click());
  expect(button("notifications.finish")).toBe(enable);
});

it("returns control from a subscribe timeout without binding the old attempt", async () => {
  vi.mocked(push.subscribeFromGesture).mockRejectedValueOnce(new Error("push_subscribe_timeout"));
  await act(async () => button("notifications.enable").click());
  const finish = button("notifications.finish");
  await act(async () => finish.click());
  expect(alert()).toBe("notifications.error.subscribeTimeout");
  expect(finish.hasAttribute("aria-disabled")).toBe(false);
  expect(push.bindSubscription).not.toHaveBeenCalled();
  await act(async () => finish.click());
  expect(push.bindSubscription).toHaveBeenCalledExactlyOnceWith(subscription);
});

it("offers retry when a focused status check times out", async () => {
  vi.mocked(push.findBrowserSubscription).mockRejectedValueOnce(new Error("push_status_timeout"));
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(alert()).toBe("notifications.error.statusTimeout");
  const retry = button("notifications.retry");
  expect(retry.hasAttribute("aria-disabled")).toBe(false);
  await act(async () => retry.click());
  expect(status()).toBe("notifications.status.disabled");
});

it("keeps focus on the one button that carries the next step", async () => {
  const next = button("notifications.enable");
  next.focus();
  await act(async () => next.click());
  expect(status()).toBe("notifications.ready");
  expect(button("notifications.finish")).toBe(next);
  expect(document.activeElement).toBe(next);
  await act(async () => next.click());
  expect(status()).toBe("notifications.status.enabled");
  expect(button("notifications.disable")).toBe(next);
  expect(document.activeElement).toBe(next);
});

it("asks for permission again when it was reset after enabling", async () => {
  bound = entry;
  vi.mocked(push.existingPushSetup).mockResolvedValue(prepared);
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.disabled");
  await act(async () => button("notifications.enable").click());
  expect(requestPermission).toHaveBeenCalledOnce();
  expect(push.subscribeFromGesture).not.toHaveBeenCalled();
});

it("keeps the way out of a subscription it made but could not bind", async () => {
  vi.mocked(push.bindSubscription).mockRejectedValue(new Error("push_origin_invalid"));
  vi.mocked(push.findBrowserSubscription).mockImplementation(async () =>
    vi.mocked(push.subscribeFromGesture).mock.calls.length ? entry : null,
  );
  await act(async () => button("notifications.enable").click());
  await act(async () => button("notifications.finish").click());
  // Another tab may have made the subscription the browser handed back, so
  // it is not taken for this page's own.
  expect(status()).toBe("notifications.status.unbound");
  expect(alert()).toBe("notifications.error.originInvalid");
  expect(button("notifications.removeSaved")).toBeDefined();
  // The same step can be tried again.
  expect(button("notifications.finish")).toBeDefined();
});

it("keeps warning about a subscription the browser already had when binding it fails", async () => {
  // subscribe() returns the subscription the browser already has.
  vi.mocked(push.findBrowserSubscription).mockResolvedValue(entry);
  vi.mocked(push.isBoundSubscription).mockResolvedValue(false);
  vi.mocked(push.existingPushSetup).mockResolvedValue(prepared);
  vi.mocked(push.bindSubscription).mockRejectedValue(new Error("push_unavailable"));
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.unbound");
  await act(async () => button("notifications.enable").click());
  expect(push.subscribeFromGesture).toHaveBeenCalledOnce();
  expect(status()).toBe("notifications.status.unbound");
  expect(alert()).toBe("notifications.error.serverUnavailable");
  expect(button("notifications.removeSaved")).toBeDefined();
});

it("reports a sign-in that ended while notifications were being prepared", async () => {
  vi.mocked(push.preparePush).mockRejectedValue(new Error("permission_denied"));
  await act(async () => button("notifications.enable").click());
  expect(alert()).toBe("notifications.error.signedOut");
  expect(push.subscribeFromGesture).not.toHaveBeenCalled();
});

it("subscribes in one gesture when permission, key and manager are already available", async () => {
  vi.mocked(push.existingPushSetup).mockResolvedValue(prepared);
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  await act(async () => {
    button("notifications.enable").click();
    expect(push.subscribeFromGesture).toHaveBeenCalledExactlyOnceWith(prepared);
  });
  expect(requestPermission).not.toHaveBeenCalled();
  expect(push.preparePush).not.toHaveBeenCalled();
  expect(status()).toBe("notifications.status.enabled");
});

it("does not prepare a key or subscribe when permission is denied", async () => {
  requestPermission.mockResolvedValue("denied");
  const announced = vi.fn();
  window.addEventListener("cccc:push-status", announced);
  await act(async () => button("notifications.enable").click());
  window.removeEventListener("cccc:push-status", announced);
  expect(push.preparePush).not.toHaveBeenCalled();
  expect(push.subscribeFromGesture).not.toHaveBeenCalled();
  expect(status()).toBe("notifications.status.blocked");
  expect(alert()).toBe("notifications.error.permission");
  // The offer on the messages page rereads the status and stops offering.
  expect(announced).toHaveBeenCalled();
});

it("reports blocked permission before enabling without a subscription", async () => {
  vi.stubGlobal("Notification", { permission: "denied", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.blocked");
  expect(host.querySelectorAll("button")).toHaveLength(0);
  expect(requestPermission).not.toHaveBeenCalled();
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(status()).toBe("notifications.status.disabled");
  expect(button("notifications.enable")).toBeDefined();
});

it("lets a blocked browser remove an unbound subscription without duplicate controls", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "denied", requestPermission });
  vi.mocked(push.isBoundSubscription).mockResolvedValue(false);
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.blocked");
  expect(button("notifications.removeSaved")).toBeDefined();
  expect(host.querySelectorAll("button")).toHaveLength(1);
});

it("treats an unreadable server status as unknown and allows a retry", async () => {
  vi.mocked(push.readPushConfig).mockRejectedValueOnce(new Error("offline"));
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.unknown");
  expect(host.querySelector("button")?.textContent).toBe("notifications.retry");
  await act(async () => button("notifications.retry").click());
  expect(status()).toBe("notifications.status.disabled");
});

it("checks the server after a lost binding response before reporting failure", async () => {
  vi.mocked(push.bindSubscription).mockImplementation(async () => {
    bound = entry;
    vi.stubGlobal("Notification", { permission: "granted", requestPermission });
    throw new Error("response lost");
  });
  await act(async () => button("notifications.enable").click());
  await act(async () => button("notifications.finish").click());
  expect(status()).toBe("notifications.status.enabled");
  expect(alert()).toBeUndefined();
});

it("explains an unsupported service and keeps the browser subscription", async () => {
  vi.mocked(push.subscribeFromGesture).mockImplementation(async () => {
    vi.mocked(push.findBrowserSubscription).mockResolvedValue(entry);
    return subscription;
  });
  vi.mocked(push.bindSubscription).mockRejectedValue(new Error("push_service_unsupported"));
  await act(async () => button("notifications.enable").click());
  await act(async () => button("notifications.finish").click());
  // Not connected to this account, with the reason; nothing is removed.
  expect(status()).toBe("notifications.status.unbound");
  expect(alert()).toBe("notifications.error.serviceUnsupported");
  expect(push.removeSubscription).not.toHaveBeenCalled();
});

it("keeps the browser subscription when the sender stops during setup", async () => {
  vi.mocked(push.subscribeFromGesture).mockImplementation(async () => {
    vi.mocked(push.findBrowserSubscription).mockResolvedValue(entry);
    return subscription;
  });
  vi.mocked(push.bindSubscription).mockRejectedValue(new Error("push_sender_unavailable"));
  await act(async () => button("notifications.enable").click());
  vi.mocked(push.readPushConfig).mockResolvedValue({
    vapid_public_key: "fixture",
    subscriptions: [],
    sender: "unavailable",
  });
  await act(async () => button("notifications.finish").click());
  expect(status()).toBe("notifications.status.senderUnavailable");
  expect(alert()).toBe("notifications.error.serverUnavailable");
  // The same step can be tried again once the sender is back.
  expect(button("notifications.finish")).toBeDefined();
  expect(button("notifications.retry")).toBeDefined();
  expect(push.removeSubscription).not.toHaveBeenCalled();
});

it("does not claim to have disabled a subscription when removal fails", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  vi.mocked(push.removeSubscription).mockRejectedValue(new Error("offline"));
  await act(async () => button("notifications.disable").click());
  expect(status()).toBe("notifications.status.enabled");
  expect(alert()).toBe("notifications.error.disable");
});

it("reports a blocked device permission even when the server binding exists", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "denied", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.blocked");
  expect(button("notifications.disable")).toBeDefined();
});

it.each(["starting", "unavailable"] as const)(
  "reports a %s sender rather than claiming a saved binding can send",
  async (sender) => {
    bound = entry;
    vi.stubGlobal("Notification", { permission: "granted", requestPermission });
    vi.mocked(push.readPushConfig).mockResolvedValue({
      vapid_public_key: "fixture",
      subscriptions: [],
      sender,
    });
    await act(async () => {
      root.unmount();
      root = createRoot(host);
      root.render(<NotificationsTab />);
    });
    expect(status()).toBe("notifications.status.senderUnavailable");
    expect(button("notifications.disable")).toBeDefined();
    expect(button("notifications.retry")).toBeDefined();
    vi.mocked(push.readPushConfig).mockResolvedValue({
      vapid_public_key: "fixture",
      subscriptions: [],
      sender: "elsewhere",
    });
    await act(async () => button("notifications.retry").click());
    expect(status()).toBe("notifications.status.enabled");
  },
);

it("does not offer to enable notifications while the sender is unavailable", async () => {
  vi.mocked(push.readPushConfig).mockResolvedValue({
    vapid_public_key: "fixture",
    subscriptions: [],
    sender: "unavailable",
  });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.senderUnavailable");
  expect([...host.querySelectorAll("button")].map((item) => item.textContent)).toEqual([
    "notifications.retry",
  ]);
});

it("rechecks the account and permission when the window regains focus", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.enabled");
  vi.mocked(push.isBoundSubscription).mockResolvedValue(false);
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(status()).toBe("notifications.status.unbound");
});

it("rechecks the device permission when a background page becomes visible", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.enabled");
  vi.stubGlobal("Notification", { permission: "denied", requestPermission });
  const original = Object.getOwnPropertyDescriptor(document, "visibilityState");
  Object.defineProperty(document, "visibilityState", { configurable: true, value: "visible" });
  try {
    await act(async () => document.dispatchEvent(new Event("visibilitychange")));
    expect(status()).toBe("notifications.status.blocked");
  } finally {
    if (original) Object.defineProperty(document, "visibilityState", original);
    else Reflect.deleteProperty(document, "visibilityState");
  }
});

it("does not let an older status check overwrite the account checked on focus", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  let finishOld!: (value: Awaited<ReturnType<typeof push.readPushConfig>>) => void;
  vi.mocked(push.readPushConfig)
    .mockReturnValueOnce(new Promise((resolve) => (finishOld = resolve)))
    .mockResolvedValueOnce({ vapid_public_key: "fixture", subscriptions: [], sender: "here" });
  vi.mocked(push.isBoundSubscription).mockImplementation(async (_, config) =>
    config.subscriptions.includes("old"),
  );
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.checking");
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(status()).toBe("notifications.status.unbound");
  await act(async () =>
    finishOld({ vapid_public_key: "fixture", subscriptions: ["old"], sender: "here" }),
  );
  expect(status()).toBe("notifications.status.unbound");
});

it("rechecks once more if the window refocuses while a status check is in flight", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  let finishFirst!: (value: Awaited<ReturnType<typeof push.readPushConfig>>) => void;
  vi.mocked(push.readPushConfig)
    .mockReturnValueOnce(new Promise((resolve) => (finishFirst = resolve)))
    .mockResolvedValueOnce({
      vapid_public_key: "fixture",
      subscriptions: ["current"],
      sender: "here",
    });
  vi.mocked(push.isBoundSubscription).mockImplementation(async (_, config) =>
    config.subscriptions.includes("current"),
  );
  await act(async () => window.dispatchEvent(new Event("focus")));
  await act(async () => window.dispatchEvent(new Event("focus")));
  await act(async () =>
    finishFirst({ vapid_public_key: "fixture", subscriptions: [], sender: "here" }),
  );
  expect(status()).toBe("notifications.status.enabled");
});

it("does not start a focus check while subscription removal is in flight", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  let finishRemoval!: () => void;
  vi.mocked(push.removeSubscription).mockReturnValueOnce(
    new Promise((resolve) => (finishRemoval = resolve)),
  );
  const previousChecks = vi.mocked(push.readPushConfig).mock.calls.length;
  await act(async () => button("notifications.disable").click());
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(vi.mocked(push.readPushConfig)).toHaveBeenCalledTimes(previousChecks);
  expect(button("notifications.disable").getAttribute("aria-disabled")).toBe("true");
  bound = null;
  await act(async () => finishRemoval());
  expect(status()).toBe("notifications.status.disabled");
});

it("makes an unbound browser subscription visible and removable after a failed binding", async () => {
  vi.mocked(push.findBrowserSubscription).mockResolvedValue(entry);
  vi.mocked(push.isBoundSubscription).mockResolvedValue(false);
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.unbound");
  expect(host.textContent).toContain("notifications.removeSavedHelp");
  expect(button("notifications.enable")).toBeDefined();
  vi.mocked(push.findBrowserSubscription).mockResolvedValue(null);
  await act(async () => button("notifications.removeSaved").click());
  expect(push.removeSubscription).toHaveBeenCalledExactlyOnceWith(entry);
  expect(status()).toBe("notifications.status.disabled");
});

it("keeps the local recovery action when the server cannot be checked", async () => {
  vi.mocked(push.findBrowserSubscription).mockResolvedValue(entry);
  vi.mocked(push.readPushConfig).mockRejectedValue(new Error("offline"));
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.unknown");
  expect(button("notifications.removeSaved")).toBeDefined();
  expect(button("notifications.retry")).toBeDefined();
});

it("offers to reconnect when the browser key differs from the server key", async () => {
  bound = entry;
  vi.mocked(push.subscriptionKeyMatches).mockReturnValue(false);
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.keyMismatch");
  expect(button("notifications.removeSaved")).toBeDefined();
  expect(
    [...host.querySelectorAll("button")].some(
      (item) => item.textContent === "notifications.enable",
    ),
  ).toBe(false);
});

it("checks again on focus without dropping the button or announcing a check", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  const disable = button("notifications.disable");
  disable.focus();
  let finishCheck!: (value: Awaited<ReturnType<typeof push.readPushConfig>>) => void;
  vi.mocked(push.readPushConfig).mockReturnValueOnce(
    new Promise((resolve) => (finishCheck = resolve)),
  );

  await act(async () => window.dispatchEvent(new Event("focus")));
  // While it checks, the last status and its button stay. The button waits
  // without being disabled, which in browsers would move focus to the page.
  expect(status()).toBe("notifications.status.enabled");
  expect(button("notifications.disable")).toBe(disable);
  expect(disable.disabled).toBe(false);
  expect(disable.getAttribute("aria-disabled")).toBe("true");
  await act(async () => disable.click());
  expect(push.removeSubscription).not.toHaveBeenCalled();

  await act(async () =>
    finishCheck({ vapid_public_key: "fixture", subscriptions: [], sender: "here" }),
  );
  expect(button("notifications.disable")).toBe(disable);
  expect(disable.hasAttribute("aria-disabled")).toBe(false);
  expect(document.activeElement).toBe(disable);
});

it("drops an earlier error once a check gives a definite status", async () => {
  requestPermission.mockResolvedValue("default");
  await act(async () => button("notifications.enable").click());
  expect(alert()).toBe("notifications.error.permission");

  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(alert()).toBeUndefined();
  expect(status()).toBe("notifications.status.disabled");
});

function levelRadio(value: push.PushNotificationLevel): HTMLInputElement | null {
  return host.querySelector<HTMLInputElement>(
    `input[type="radio"][name="push-notification-level"][value="${value}"]`,
  );
}

it("shows the notification level selector only when notifications are enabled and switches via PATCH", async () => {
  expect(levelRadio("all")).toBeNull();
  expect(levelRadio("requests_only")).toBeNull();

  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  vi.mocked(push.boundSubscriptionLevel).mockResolvedValue("requests_only");
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  expect(status()).toBe("notifications.status.enabled");
  expect(levelRadio("requests_only")?.checked).toBe(true);
  expect(levelRadio("all")?.checked).toBe(false);

  // Clicking the already-selected option does not call PATCH.
  await act(async () => levelRadio("requests_only")!.click());
  expect(push.updateSubscriptionLevel).not.toHaveBeenCalled();

  // Switching to "all" sends PATCH and updates checked state.
  await act(async () => levelRadio("all")!.click());
  expect(push.updateSubscriptionLevel).toHaveBeenCalledExactlyOnceWith(
    subscription.endpoint,
    "all",
  );
  expect(levelRadio("all")?.checked).toBe(true);
  expect(alert()).toBeUndefined();

  // Turning notifications off hides the selector again.
  await act(async () => button("notifications.disable").click());
  expect(status()).toBe("notifications.status.disabled");
  expect(levelRadio("all")).toBeNull();
});

it("keeps focus and ignores extra clicks while a level update is in flight", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  let finishPatch!: (level: push.PushNotificationLevel) => void;
  vi.mocked(push.updateSubscriptionLevel).mockReturnValueOnce(
    new Promise((resolve) => (finishPatch = resolve)),
  );
  const requestsRadio = levelRadio("requests_only")!;
  requestsRadio.focus();
  await act(async () => requestsRadio.click());
  expect(requestsRadio.disabled).toBe(false);
  expect(requestsRadio.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(requestsRadio);

  await act(async () => levelRadio("all")!.click());
  expect(push.updateSubscriptionLevel).toHaveBeenCalledOnce();

  await act(async () => finishPatch("requests_only"));
  expect(levelRadio("requests_only")?.checked).toBe(true);
  expect(requestsRadio.hasAttribute("aria-disabled")).toBe(false);
});

it("refreshes on 404 push_subscription_not_found and reports the error", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  vi.mocked(push.updateSubscriptionLevel).mockRejectedValueOnce(
    new Error("push_subscription_not_found"),
  );
  vi.mocked(push.isBoundSubscription).mockResolvedValue(false);
  await act(async () => levelRadio("requests_only")!.click());
  expect(status()).toBe("notifications.status.unbound");
  expect(alert()).toBe("notifications.error.subscriptionNotFound");
  expect(levelRadio("requests_only")).toBeNull();
});

it("stays quiet when a lost PATCH response actually saved the requested level", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  vi.mocked(push.updateSubscriptionLevel).mockRejectedValueOnce(new Error("NETWORK_ERROR"));
  vi.mocked(push.boundSubscriptionLevel).mockResolvedValueOnce("requests_only");
  await act(async () => levelRadio("requests_only")!.click());
  expect(status()).toBe("notifications.status.enabled");
  expect(levelRadio("requests_only")?.checked).toBe(true);
  expect(alert()).toBeUndefined();
});

it("reports a generic level update failure when the server did not change the level", async () => {
  bound = entry;
  vi.stubGlobal("Notification", { permission: "granted", requestPermission });
  await act(async () => {
    root.unmount();
    root = createRoot(host);
    root.render(<NotificationsTab />);
  });
  vi.mocked(push.updateSubscriptionLevel).mockRejectedValueOnce(new Error("NETWORK_ERROR"));
  vi.mocked(push.boundSubscriptionLevel).mockResolvedValueOnce("all");
  await act(async () => levelRadio("requests_only")!.click());
  expect(status()).toBe("notifications.status.enabled");
  expect(levelRadio("all")?.checked).toBe(true);
  expect(alert()).toBe("notifications.error.updateLevel");
});

describe("a test notification", () => {
  const testNote = () => host.querySelectorAll('[role="status"]')[1]?.textContent ?? "";
  const showEnabled = async () => {
    bound = entry;
    vi.stubGlobal("Notification", { permission: "granted", requestPermission });
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(status()).toBe("notifications.status.enabled");
  };

  it("is offered only once this browser is enabled", async () => {
    expect(status()).toBe("notifications.status.disabled");
    expect(() => button("notifications.test")).toThrow();
    await showEnabled();
    expect(button("notifications.test")).toBeDefined();
  });

  it("asks for the subscription the browser has now, and says only that it was accepted", async () => {
    await showEnabled();
    // The browser subscribed again since the page read it.
    const renewed = { subscription: { endpoint: "https://push.example/renewed" } };
    bound = renewed as push.BrowserSubscription;
    vi.mocked(push.requestTestNotification).mockResolvedValue({ accepted: true });
    vi.useFakeTimers();

    await act(async () => button("notifications.test").click());
    expect(push.requestTestNotification).toHaveBeenCalledExactlyOnceWith(
      "https://push.example/renewed",
      "ja",
    );
    expect(testNote()).toBe("notifications.testAccepted");
    expect(alert()).toBeUndefined();

    // "Lock now" is true only until the server tries, five seconds on.
    await act(async () => vi.advanceTimersByTime(4900));
    expect(testNote()).toBe("notifications.testAccepted");
    await act(async () => vi.advanceTimersByTime(100));
    expect(testNote()).toBe("");
    // No word about where to look until the notification has had time to arrive.
    await act(async () => vi.advanceTimersByTime(9900));
    expect(testNote()).toBe("");
    await act(async () => vi.advanceTimersByTime(100));
    expect(testNote()).toBe("notifications.testHelp");
    expect(alert()).toBeUndefined();
  });

  it("drops what a test said once the page shows another subscription, or none", async () => {
    await showEnabled();
    vi.mocked(push.requestTestNotification).mockResolvedValue({ accepted: true });
    vi.useFakeTimers();
    await act(async () => button("notifications.test").click());
    expect(testNote()).toBe("notifications.testAccepted");

    // Disabled, then enabled again with a new subscription: nothing was asked for it.
    await act(async () => button("notifications.disable").click());
    expect(status()).toBe("notifications.status.disabled");
    bound = { subscription: { endpoint: "https://push.example/next" } } as push.BrowserSubscription;
    vi.stubGlobal("Notification", { permission: "granted", requestPermission });
    await act(async () => window.dispatchEvent(new Event("focus")));
    expect(status()).toBe("notifications.status.enabled");
    expect(testNote()).toBe("");
    await act(async () => vi.advanceTimersByTime(20000));
    expect(testNote()).toBe("");
  });

  it("ends the wait message when the wait is over", async () => {
    await showEnabled();
    vi.mocked(push.requestTestNotification).mockResolvedValue({
      accepted: false,
      code: "push_test_cooldown",
      retryAfterSeconds: 3,
    });
    vi.useFakeTimers();
    await act(async () => button("notifications.test").click());
    expect(testNote()).toBe("notifications.testCooldown:3");
    await act(async () => vi.advanceTimersByTime(2900));
    expect(testNote()).toBe("notifications.testCooldown:3");
    await act(async () => vi.advanceTimersByTime(100));
    expect(testNote()).toBe("");
  });

  it("says another Web process sends the notifications instead of offering a test", async () => {
    vi.mocked(push.readPushConfig).mockResolvedValue({
      vapid_public_key: "fixture",
      subscriptions: [],
      sender: "elsewhere",
    });
    await showEnabled();
    expect(() => button("notifications.test")).toThrow();
    expect(host.textContent).toContain("notifications.testElsewhere");
    expect(push.requestTestNotification).not.toHaveBeenCalled();
  });

  it("says how long to wait, and which failures are not the device's", async () => {
    await showEnabled();
    vi.mocked(push.requestTestNotification).mockResolvedValueOnce({
      accepted: false,
      code: "push_test_cooldown",
      retryAfterSeconds: 12,
    });
    await act(async () => button("notifications.test").click());
    expect(testNote()).toBe("notifications.testCooldown:12");

    vi.mocked(push.requestTestNotification).mockResolvedValueOnce({
      accepted: false,
      code: "push_sender_elsewhere",
    });
    await act(async () => button("notifications.test").click());
    expect(testNote()).toBe("");
    expect(alert()).toBe("notifications.testElsewhere");

    // No answer: the server may have accepted it, so it is neither done nor failed.
    vi.mocked(push.requestTestNotification).mockResolvedValueOnce({
      accepted: false,
      code: "NETWORK_ERROR",
    });
    await act(async () => button("notifications.test").click());
    expect(alert()).toBe("notifications.testUnknown");
  });

  it("does not ask when the browser no longer has a subscription", async () => {
    await showEnabled();
    bound = null;
    await act(async () => button("notifications.test").click());
    expect(push.requestTestNotification).not.toHaveBeenCalled();
    expect(alert()).toBe("notifications.error.subscriptionNotFound");
  });
});
