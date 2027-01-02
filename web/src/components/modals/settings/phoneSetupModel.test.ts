import { describe, expect, it } from "vite-plus/test";

import {
  activePhoneRoute,
  chosenPhoneEntry,
  entryLacksPush,
  phoneEntryReasonKey,
} from "./phoneSetupModel";

const saved = { reachOwned: false, provider: "manual", webHost: "0.0.0.0", webPublicUrl: "" };

describe("activePhoneRoute", () => {
  it("follows the saved settings, not what the person picked", () => {
    expect(activePhoneRoute(saved)).toEqual({ route: "lan", via: "listener" });
    expect(activePhoneRoute({ ...saved, provider: "tailscale", webHost: "127.0.0.1" })).toEqual({
      route: "tailscale",
      via: "listener",
    });
    expect(activePhoneRoute({ ...saved, webPublicUrl: "https://cccc.example.net/" })).toEqual({
      route: "away",
      via: "listener",
    });
    expect(activePhoneRoute({ ...saved, reachOwned: true })).toEqual({
      route: "away",
      via: "reach",
    });
    expect(activePhoneRoute({ ...saved, provider: "reach" })).toEqual({
      route: "away",
      via: "reach",
    });
  });

  it("has no route while only this computer can open CCCC", () => {
    expect(activePhoneRoute({ ...saved, webHost: "127.0.0.1" })).toBeNull();
    expect(activePhoneRoute({ ...saved, provider: "off" })).toBeNull();
  });
});

describe("phoneEntryReasonKey", () => {
  it("gives each reason its own sentence", () => {
    const keys = [
      "local_only",
      "not_running",
      "invalid_public_url",
      "no_lan_address",
      "tailscale_unconfirmed",
      "wsl_nat",
      "wsl_unknown",
      "use_membership",
    ].map((reason) => phoneEntryReasonKey(reason, true));
    expect(keys).toEqual([
      "localOnly",
      "notRunning",
      "invalidPublicUrl",
      "noLan",
      "tailscale",
      "wsl",
      "wsl",
      "remoteOffline",
    ]);
  });

  it("offers Apply now only where this Web can apply", () => {
    expect(phoneEntryReasonKey("binding_mismatch", true)).toBe("bindingMismatchApply");
    expect(phoneEntryReasonKey("binding_mismatch", false)).toBe("bindingMismatch");
  });

  it("says it could not read the address for anything it does not know", () => {
    expect(phoneEntryReasonKey("from_a_newer_server", true)).toBe("failed");
    expect(phoneEntryReasonKey(null, true)).toBe("failed");
    expect(phoneEntryReasonKey(undefined, false)).toBe("failed");
  });
});

describe("chosenPhoneEntry", () => {
  const wifi = { url: "http://192.168.1.7:8848/ui/", interface: "Wi-Fi" };
  const cable = { url: "http://10.1.0.4:8848/ui/", interface: "eth0" };

  it("uses a single address as it is", () => {
    expect(chosenPhoneEntry([wifi], null)).toBe(wifi);
  });

  it("of several, shows only the one picked, and none that is no longer offered", () => {
    expect(chosenPhoneEntry([wifi, cable], null)).toBeNull();
    expect(chosenPhoneEntry([wifi, cable], cable.url)).toBe(cable);
    expect(chosenPhoneEntry([wifi, cable], "http://172.16.0.9:8848/ui/")).toBeNull();
  });
});

describe("entryLacksPush", () => {
  it("is true for plain http only", () => {
    expect(entryLacksPush("http://192.168.1.7:8848/ui/")).toBe(true);
    expect(entryLacksPush(" HTTP://cccc.example.net/ui/")).toBe(true);
    expect(entryLacksPush("https://cccc.example.net/ui/")).toBe(false);
  });
});
