// @vitest-environment happy-dom
import QRCode from "qrcode";
import { cloneElement, isValidElement, type ReactElement } from "react";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import * as api from "../../../services/api";
import type { ApiResponse } from "../../../services/api/base";
import type { PhoneEntry, RemoteAccessState } from "../../../types";
import { copyTextToClipboard } from "../../../utils/copy";
import { PhoneSetupGuide } from "./PhoneSetupGuide";
import type { MembershipState } from "./reachMembershipModel";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, unknown>) =>
      values && "group" in values ? `${key}:${String(values.group)}` : key,
    i18n: { language: "en", resolvedLanguage: "en" },
  }),
  Trans: ({ i18nKey, components }: { i18nKey: string; components?: ReactElement[] }) => {
    const link = components?.[0];
    return isValidElement(link) ? cloneElement(link, {}, i18nKey) : i18nKey;
  },
}));
vi.mock("../../../services/api", async (original) => ({
  ...(await original<typeof import("../../../services/api")>()),
  fetchPhoneEntries: vi.fn(),
}));
vi.mock("../../../utils/copy", () => ({ copyTextToClipboard: vi.fn(async () => true) }));

type Answer = { entries: PhoneEntry[]; reason: string | null } | "failed";

function answer(value: Answer): ApiResponse<{ remote_access: RemoteAccessState }> {
  if (value === "failed") return { ok: false, error: { code: "x", message: "x" } };
  const remote = {
    provider: "manual",
    mode: "tailnet_only",
    require_access_token: true,
    enabled: true,
    status: "running",
    // The configured endpoint a phone cannot open: it must never be shown or copied.
    endpoint: "http://0.0.0.0:8848",
    diagnostics: { phone_entries: value.entries, phone_entry_reason: value.reason },
  } as RemoteAccessState;
  return { ok: true, result: { remote_access: remote } };
}

const lan = { route: "lan" as const, via: "listener" as const };
const reach = { route: "away" as const, via: "reach" as const };
const online: MembershipState = {
  logged_in: true,
  online: true,
  hostname: "https://d-one.example",
  web_url: "https://d-one.example/ui/",
};

describe("PhoneSetupGuide", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  const drawn = new Map<string, (url: string) => void>();
  const onSetUpRoute = vi.fn();
  const onCreateGroupToken = vi.fn();
  const onCreateWebLogin = vi.fn(async () => "https://d-one.example/ui/#login=wlg_one");

  type Props = Partial<Parameters<typeof PhoneSetupGuide>[0]>;
  const render = (props: Props = {}) =>
    act(async () =>
      root.render(
        <PhoneSetupGuide
          isActive
          active={lan}
          listenerKey="one"
          applySupported
          webPort="8848"
          membership={null}
          membershipBusy={false}
          groupTitle="Refunds"
          onCreateGroupToken={onCreateGroupToken}
          onCreateWebLogin={onCreateWebLogin}
          onSetUpRoute={onSetUpRoute}
          onCopied={() => undefined}
          onCopyFailed={() => undefined}
          {...props}
        />,
      ),
    );
  const text = () => host.textContent ?? "";
  const button = (label: string) =>
    [...host.querySelectorAll<HTMLButtonElement>("button")].find(
      (item) => item.textContent === label,
    );
  const qr = () => host.querySelector("[data-phone-guide-entry] img")?.getAttribute("src");
  const draw = (url: string) => act(async () => drawn.get(url)?.(`data:${url}`));

  beforeEach(() => {
    vi.clearAllMocks();
    drawn.clear();
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.spyOn(QRCode, "toDataURL").mockImplementation(
      ((value: string) => new Promise((resolve) => drawn.set(value, resolve))) as never,
    );
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("gives the one address the server found as text, code and copy, never the endpoint", async () => {
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(
      answer({
        entries: [{ url: "http://192.168.1.7:8848/ui/", interface: "Wi-Fi" }],
        reason: null,
      }),
    );
    await render();
    await draw("http://192.168.1.7:8848/ui/");

    expect(text()).toContain("http://192.168.1.7:8848/ui/");
    expect(qr()).toBe("data:http://192.168.1.7:8848/ui/");
    expect(text()).not.toContain("0.0.0.0");
    // A phone-width screen hides the code, and with it the note that explains the code.
    const narrowHidden = (node: Element | null | undefined) =>
      node?.closest(".hidden")?.classList.contains("sm:block") ?? false;
    const note = [...host.querySelectorAll("p, div")].find(
      (node) => node.textContent === "webAccess.phoneGuide.qrOnlyAddress",
    );
    expect(note).toBeDefined();
    expect(narrowHidden(host.querySelector("[data-phone-guide-entry] img"))).toBe(true);
    expect(narrowHidden(note)).toBe(true);
    await act(async () => button("webAccess.reach.copy")!.click());
    expect(copyTextToClipboard).toHaveBeenCalledWith("http://192.168.1.7:8848/ui/");
    expect(button("webAccess.reach.copied")).toBeDefined();
    // Plain http: the last step says notifications will not come, instead of how to test them.
    expect(text()).toContain("webAccess.phoneGuide.httpNoPush");
    expect(text()).not.toContain("webAccess.phoneGuide.testSteps");
  });

  it("lets the person pick among several addresses and labels only the copied one", async () => {
    const wifi = "http://192.168.1.7:8848/ui/";
    const cable = "http://10.1.0.4:8848/ui/";
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(
      answer({
        entries: [
          { url: wifi, interface: "Wi-Fi" },
          { url: cable, interface: "eth0" },
        ],
        reason: null,
      }),
    );
    await render();

    expect(text()).toContain("webAccess.phoneGuide.entry.pickOne");
    expect(host.querySelector("[data-phone-guide-entry]")).toBeNull();
    const radios = [...host.querySelectorAll<HTMLInputElement>('input[type="radio"]')];
    expect(radios.map((radio) => radio.value)).toEqual([wifi, cable]);

    await act(async () => radios[0].click());
    await draw(wifi);
    expect(qr()).toBe(`data:${wifi}`);
    await act(async () => button("webAccess.reach.copy")!.click());
    expect(button("webAccess.reach.copied")).toBeDefined();

    // Another address right after: the label must not claim the clipboard holds it.
    await act(async () => radios[1].click());
    expect(text()).toContain(cable);
    expect(button("webAccess.reach.copied")).toBeUndefined();
    expect(button("webAccess.reach.copy")).toBeDefined();
  });

  it("sends a hand-typed http public URL to https, and same Wi-Fi to another route", async () => {
    const away = { route: "away" as const, via: "listener" as const };
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(
      answer({ entries: [{ url: "http://cccc.example.net/ui/", interface: null }], reason: null }),
    );
    await render({ active: away });
    expect(text()).toContain("http://cccc.example.net/ui/");
    expect(text()).toContain("webAccess.phoneGuide.httpNoPushUrl");
    expect(text().match(/webAccess\.phoneGuide\.httpNoPush(?!Url)/g)).toBeNull();

    // No address yet: the route alone says it, without pointing at an address.
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(answer({ entries: [], reason: "wsl_nat" }));
    await render({ active: lan, listenerKey: "two" });
    expect(text()).toContain("webAccess.phoneGuide.httpNoPush");
    expect(text()).not.toContain("webAccess.phoneGuide.httpNoPushUrl");
  });

  it("says why there is no address, in the words for that reason", async () => {
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(
      answer({ entries: [], reason: "binding_mismatch" }),
    );
    await render();
    expect(text()).toContain("webAccess.phoneGuide.entry.bindingMismatchApply");
    expect(host.querySelector("[data-phone-guide-entry]")).toBeNull();

    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(answer("failed"));
    await render({ listenerKey: "two" });
    expect(text()).toContain("webAccess.phoneGuide.entry.failed");
  });

  it("points WSL without mirrored networking at the guide section", async () => {
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(answer({ entries: [], reason: "wsl_nat" }));
    await render();
    const link = host.querySelector<HTMLAnchorElement>('a[href$="#wsl-networking"]');
    expect(link?.textContent).toBe("webAccess.phoneGuide.entry.wsl");
  });

  it("never shows an old answer's address after the listener changed", async () => {
    const old = "http://192.168.1.7:8848/ui/";
    const next = "http://10.1.0.4:8848/ui/";
    vi.mocked(api.fetchPhoneEntries).mockResolvedValueOnce(
      answer({ entries: [{ url: old, interface: "Wi-Fi" }], reason: null }),
    );
    await render();
    await draw(old);
    // Start from the old address really on screen, so its absence later means something.
    expect(text()).toContain(old);
    expect(qr()).toBe(`data:${old}`);

    let late: (value: ReturnType<typeof answer>) => void = () => undefined;
    let fresh: (value: ReturnType<typeof answer>) => void = () => undefined;
    vi.mocked(api.fetchPhoneEntries)
      .mockImplementationOnce(() => new Promise((resolve) => (late = resolve as never)))
      .mockImplementationOnce(() => new Promise((resolve) => (fresh = resolve as never)));
    await render({ listenerKey: "two" });
    expect(text()).not.toContain(old);
    await render({ listenerKey: "three" });
    await act(async () =>
      late(answer({ entries: [{ url: old, interface: "Wi-Fi" }], reason: null })),
    );
    expect(text()).not.toContain(old);
    expect(text()).toContain("common:loading");

    await act(async () =>
      fresh(answer({ entries: [{ url: next, interface: "eth0" }], reason: null })),
    );
    await draw(next);
    expect(text()).toContain(next);
    expect(qr()).toBe(`data:${next}`);
    expect(text()).not.toContain(old);
  });

  it("reads nothing while hidden, local only or on a route that is not on", async () => {
    await render({ isActive: false });
    await render({ isActive: true, active: null });
    expect(text()).toContain("webAccess.phoneGuide.routePrompt");
    expect(api.fetchPhoneEntries).not.toHaveBeenCalled();

    await render({ active: lan });
    vi.mocked(api.fetchPhoneEntries).mockClear();
    const tailscale = [...host.querySelectorAll<HTMLButtonElement>('[role="radio"]')].find(
      (item) => item.textContent === "webAccess.phoneGuide.routeTailscale",
    )!;
    await act(async () => tailscale.click());
    expect(api.fetchPhoneEntries).not.toHaveBeenCalled();
    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-phone-guide-set-up]")!.click(),
    );
    expect(onSetUpRoute).toHaveBeenCalledWith("tailscale");
  });

  it("draws only Remote Access's current public address, never a sign-in link", async () => {
    await render({ active: reach, membership: online });
    await draw("https://d-one.example");
    expect(qr()).toBe("data:https://d-one.example");
    expect(api.fetchPhoneEntries).not.toHaveBeenCalled();
    expect(text()).toContain("webAccess.phoneGuide.testSteps");

    await render({ active: reach, membership: { ...online, hostname: "https://d-two.example" } });
    expect(qr()).toBeUndefined();
    await draw("https://d-two.example");
    expect(qr()).toBe("data:https://d-two.example");
    expect([...drawn.keys()]).toEqual(["https://d-one.example", "https://d-two.example"]);

    await render({
      active: reach,
      membership: { ...online, hostname: "https://d-one.example/ui/?token=acc_secret" },
    });
    expect(host.querySelector("[data-phone-guide-entry]")).toBeNull();
    expect(text()).toContain("webAccess.reach.publicAddressMissing");
    // No address in step 2, so no link that would sign in at it.
    expect(button("webAccess.reach.copyAdminLink")).toBeUndefined();

    await render({ active: reach, membership: { ...online, online: false } });
    expect(text()).toContain("webAccess.phoneGuide.entry.remoteOffline");
    expect(text()).not.toContain("webAccess.phoneGuide.adminTitle");
    expect(button("webAccess.reach.copyAdminLink")).toBeUndefined();
  });

  it("makes a one-time link only when asked, and offers a token for the open group", async () => {
    await render({ active: reach, membership: online });
    expect(onCreateWebLogin).not.toHaveBeenCalled();
    await act(async () => button("webAccess.reach.copyAdminLink")!.click());
    expect(onCreateWebLogin).toHaveBeenCalledOnce();
    expect(copyTextToClipboard).toHaveBeenCalledWith("https://d-one.example/ui/#login=wlg_one");

    expect(text()).toContain("webAccess.phoneGuide.scopedTitle:Refunds");
    await act(async () => button("webAccess.phoneGuide.scopedAction")!.click());
    expect(onCreateGroupToken).toHaveBeenCalledOnce();

    await render({ active: reach, membership: online, onCreateGroupToken: null });
    expect(button("webAccess.phoneGuide.scopedAction")).toBeUndefined();
    expect(text()).not.toContain("webAccess.phoneGuide.signInLater");
  });

  // The link signs in at Remote Access's address; a page scanned from the Wi-Fi address would
  // stay signed out.
  it("offers the one-time link only while step 2 shows Remote Access's address", async () => {
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(
      answer({
        entries: [{ url: "http://192.168.1.7:8848/ui/", interface: "Wi-Fi" }],
        reason: null,
      }),
    );
    await render({ active: lan, membership: online });
    expect(text()).toContain("http://192.168.1.7:8848/ui/");
    expect(button("webAccess.reach.copyAdminLink")).toBeUndefined();
    expect(text()).toContain("webAccess.phoneGuide.scopedTitle:Refunds");

    await render({ active: reach, membership: online });
    expect(button("webAccess.reach.copyAdminLink")).toBeDefined();
    // Picking another route leaves step 2 without that address, so the link goes too.
    const lanChoice = [...host.querySelectorAll<HTMLButtonElement>('[role="radio"]')].find(
      (item) => item.textContent === "webAccess.phoneGuide.routeLan",
    )!;
    await act(async () => lanChoice.click());
    expect(button("webAccess.reach.copyAdminLink")).toBeUndefined();
  });

  it("says where sign-in comes from when neither way is available yet", async () => {
    await render({ active: null, onCreateGroupToken: null });
    expect(text()).toContain("webAccess.phoneGuide.signInLater");
    expect(button("webAccess.reach.copyAdminLink")).toBeUndefined();
  });

  it("points to a token, not to a connection that is already on, once step 2 has an address", async () => {
    // No Group is open, so there is no token for one, and this route has no one-time link.
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(
      answer({
        entries: [{ url: "http://192.168.1.7:8848/ui/", interface: "Wi-Fi" }],
        reason: null,
      }),
    );
    await render({ active: lan, onCreateGroupToken: null });
    expect(text()).toContain("http://192.168.1.7:8848/ui/");
    expect(text()).toContain("webAccess.phoneGuide.signInWithToken");
    expect(text()).not.toContain("webAccess.phoneGuide.signInLater");

    // The same page before the server found an address still says the connection comes first.
    vi.mocked(api.fetchPhoneEntries).mockResolvedValue(
      answer({ entries: [], reason: "no_lan_address" }),
    );
    await render({ active: lan, listenerKey: "two", onCreateGroupToken: null });
    expect(text()).toContain("webAccess.phoneGuide.signInLater");
    expect(text()).not.toContain("webAccess.phoneGuide.signInWithToken");
  });
});
