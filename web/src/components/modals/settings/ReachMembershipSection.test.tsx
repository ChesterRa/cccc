// @vitest-environment happy-dom
import QRCode from "qrcode";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vite-plus/test";

import { ReachMembershipSection } from "./ReachMembershipSection";
import type { MembershipState } from "./reachMembershipModel";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: "en", resolvedLanguage: "en" },
  }),
}));

const noop = () => undefined;

type Options = { membershipError?: string; membershipBusy?: boolean; hasAdminToken?: boolean };

function props(membership: MembershipState | null, options: Options = {}) {
  return {
    membership,
    membershipBusy: options.membershipBusy ?? false,
    membershipError: options.membershipError ?? "",
    membershipPollReady: true,
    hasAdminToken: options.hasAdminToken ?? false,
    reachBusy: false,
    reachAction: null,
    reachChecking: false,
    reachCheckExpired: false,
    onCheckReach: noop,
    onConnectAccount: noop,
    onPollAccount: noop,
    onOpenAccount: noop,
    onCreateAdminToken: noop,
    onCreateWebLogin: async () =>
      "https://reach.example.test/api/v1/web_access/exchange?code=wlg_test",
    onReachOn: noop,
    onReachOff: noop,
    onCopied: noop,
    onCopyFailed: noop,
  };
}

function render(membership: MembershipState | null, options: Options = {}) {
  return renderToStaticMarkup(<ReachMembershipSection {...props(membership, options)} />);
}

describe("ReachMembershipSection", () => {
  it("starts account authorization in place instead of routing setup away", () => {
    const html = render({ logged_in: false });

    expect(html).toContain("webAccess.reach.setup");
    expect(html).toContain("webAccess.reach.loggedOut");
    expect(html).not.toContain("webAccess.reach.manageAccount");
    expect(html).not.toContain("webAccess.reach.start");
  });

  it("keeps pending approval and status checking in the same surface", () => {
    const html = render({
      logged_in: false,
      account_origin: "https://account.example/",
      pending: {
        user_code: "ABCD-EFGH",
        verification_uri_complete: "https://account.example/device?user_code=ABCD-EFGH",
        interval: 5,
      },
    });

    expect(html).toContain("ABCD-EFGH");
    expect(html).toContain("account.example/device?user_code=ABCD-EFGH");
    expect(html).toContain("webAccess.reach.openApproval");
    expect(html).toContain("webAccess.reach.checkAgain");
  });

  it("shows one tokenless public address and never renders the admin token URL", () => {
    const html = render(
      {
        logged_in: true,
        hostname: "https://d-one.example",
        web_url: "https://d-one.example/ui/",
        online: true,
      },
      { hasAdminToken: true },
    );

    expect(html).toContain("https://d-one.example");
    expect(html).toContain("webAccess.reach.publicAddressLabel");
    expect(html).toContain("webAccess.reach.adminAccessSummary");
    expect(html).toContain("webAccess.reach.copyAdminLink");
    expect(html).not.toContain("token=admin-secret");
    expect(html).not.toContain("webAccess.reach.webLabel");
  });

  it("explains phone access only while there is a safe public address to open", () => {
    const linked = { logged_in: true, web_url: "https://d-one.example/ui/", online: true };
    const text = "webAccess.reach.phoneHelp";

    expect(render({ ...linked, hostname: "https://d-one.example" })).toContain(text);
    expect(
      render({ ...linked, hostname: "https://d-one.example/ui/?token=acc_secret" }),
    ).not.toContain(text);
    expect(render({ ...linked, hostname: "https://d-one.example", online: false })).not.toContain(
      text,
    );
  });

  it("draws only the current public address in the code, never a sign-in link", async () => {
    const waiting = new Map<string, (url: string) => void>();
    vi.spyOn(QRCode, "toDataURL").mockImplementation(
      ((value: string) => new Promise((resolve) => waiting.set(value, resolve))) as never,
    );
    const container = document.createElement("div");
    const root = createRoot(container);
    const show = (name: string) =>
      act(async () =>
        root.render(
          <ReachMembershipSection
            {...props({
              logged_in: true,
              hostname: `https://${name}.example`,
              web_url: `https://${name}.example/ui/`,
              online: true,
            })}
          />,
        ),
      );
    const code = () => container.querySelector("img")?.getAttribute("src");

    await show("d-one");
    expect(code()).toBeUndefined();
    await act(async () => waiting.get("https://d-one.example")!("data:one"));
    expect(code()).toBe("data:one");
    await show("d-two");
    expect(code()).toBeUndefined();
    await act(async () => waiting.get("https://d-two.example")!("data:two"));
    expect(code()).toBe("data:two");
    expect([...waiting.keys()]).toEqual(["https://d-one.example", "https://d-two.example"]);
    await act(async () => root.unmount());
  });

  it("offers the first missing prerequisite before Reach can start", () => {
    const missingToken = render({ logged_in: true, online: false });
    const ready = render({ logged_in: true, online: false }, { hasAdminToken: true });

    expect(missingToken).toContain("webAccess.reach.createAdminToken");
    expect(missingToken).not.toContain(">webAccess.reach.start</button>");
    expect(ready).toContain(">webAccess.reach.start</button>");
  });

  it("lets an offline Reach owner stop the provider without restarting it first", () => {
    const html = render(
      { logged_in: true, online: false, in_reach: true },
      { hasAdminToken: true },
    );
    const stopButton = html.match(/<button[^>]*>webAccess\.reach\.stop<\/button>/)?.[0];

    expect(stopButton).toBeTruthy();
    expect(stopButton).not.toContain(' disabled=""');
  });

  it("checks a disconnected running tunnel without offering to provision it again", () => {
    const html = render(
      {
        logged_in: true,
        reach_enabled: true,
        reach_status: "offline",
        cloudflared: { running: true },
        online: false,
      },
      { hasAdminToken: true },
    );
    expect(html).toContain("webAccess.reach.connectionStatus.offline");
    expect(html).toContain("webAccess.reach.checkConnection");
    expect(html).toContain("webAccess.reach.stop");
    expect(html).not.toContain(">webAccess.reach.start</button>");
    expect(html).not.toContain("webAccess.reach.openWeb");
  });

  it("offers an explicit startup retry when the tracked helper has stopped", () => {
    const html = render(
      {
        logged_in: true,
        reach_enabled: true,
        reach_status: "offline",
        cloudflared: { running: false },
        online: false,
      },
      { hasAdminToken: true },
    );
    expect(html).toContain("webAccess.reach.retryStart");
    expect(html).toContain("webAccess.reach.stop");
  });

  it("exposes connection failures as an inline alert", () => {
    const html = render(null, { membershipError: "account service unavailable" });

    expect(html).toContain('role="alert"');
    expect(html).toContain("account service unavailable");
  });

  it("does not replay a persisted historical failure as a current alert", () => {
    const html = render(
      { logged_in: true, online: false, last_error: "old Reach binding failure" },
      { hasAdminToken: true },
    );

    expect(html).not.toContain('role="alert"');
    expect(html).not.toContain("old Reach binding failure");
  });

  it("does not misreport the initial status check as logged out", () => {
    const html = render(null, { membershipBusy: true });

    expect(html).toContain("webAccess.reach.statusLoading");
    expect(html).not.toContain("webAccess.reach.loggedOut");
  });

  it("does not offer managed Reach on unsupported platforms", () => {
    const html = render(
      { logged_in: true, online: false, reach_supported: false },
      { hasAdminToken: true },
    );

    expect(html).toContain("webAccess.reach.statusUnsupported");
    expect(html).toContain("webAccess.reach.unsupported");
    expect(html).not.toContain(">webAccess.reach.start</button>");
  });
});
