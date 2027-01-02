import type { PhoneEntry, PhoneEntryReason } from "../../../types";
import { inferAccessGoal } from "./webAccessReachabilityModel";

export type PhoneRoute = "lan" | "tailscale" | "away";

/** The way a phone reaches this computer under the saved settings; `via` says who gives the address. */
export type ActivePhoneRoute = { route: PhoneRoute; via: "reach" | "listener" };

export function activePhoneRoute(args: {
  reachOwned: boolean;
  provider: string;
  webHost: string;
  webPublicUrl: string;
}): ActivePhoneRoute | null {
  if (args.reachOwned || args.provider === "reach") return { route: "away", via: "reach" };
  const goal = inferAccessGoal(args.provider, args.webHost, args.webPublicUrl);
  if (goal === "public") return { route: "away", via: "listener" };
  if (goal === "local") return null;
  return { route: args.provider === "tailscale" ? "tailscale" : "lan", via: "listener" };
}

/** The sentence under `webAccess.phoneGuide.entry` for a reason the server gave. */
export function phoneEntryReasonKey(
  reason: PhoneEntryReason | string | null | undefined,
  applySupported: boolean,
): string {
  switch (reason) {
    case "local_only":
      return "localOnly";
    case "binding_mismatch":
      return applySupported ? "bindingMismatchApply" : "bindingMismatch";
    case "not_running":
      return "notRunning";
    case "invalid_public_url":
      return "invalidPublicUrl";
    case "no_lan_address":
      return "noLan";
    case "tailscale_unconfirmed":
      return "tailscale";
    case "wsl_nat":
    case "wsl_unknown":
      return "wsl";
    case "use_membership":
      return "remoteOffline";
    default:
      return "failed";
  }
}

/** One address is used as it is; of several, only the one the person picked, matched by URL. */
export function chosenPhoneEntry(
  entries: PhoneEntry[],
  chosenUrl: string | null,
): PhoneEntry | null {
  if (entries.length === 1) return entries[0];
  return entries.find((entry) => entry.url === chosenUrl) ?? null;
}

/** Plain http reaches the page but not the phone's system notifications. */
export function entryLacksPush(url: string): boolean {
  return /^http:/i.test(url.trim());
}
