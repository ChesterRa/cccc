import { expect, it } from "vite-plus/test";
import { resumeRefusalErrorText } from "../../utils/resumeRefusal";
import {
  runtimeSwitchErrorMessage,
  runtimeSwitchStartError,
  savedButRefusedText,
} from "./runtimeSwitchOutcome";

it("distinguishes a Web owner from a stopped process after an incomplete switch", () => {
  expect(
    runtimeSwitchErrorMessage(
      {
        code: "actor_switch_incomplete",
        message: "source offline",
        details: { old_owner: "web_model" },
      },
      (key) => key,
    ),
  ).toBe("runtimeSwitch.incompleteWeb source offline");
});

it("explains how to resolve a busy browser or an unfinished Web turn", () => {
  expect(
    runtimeSwitchErrorMessage({ code: "actor_browser_busy", message: "busy" }, (key) => key),
  ).toBe("runtimeSwitch.browserBusy");
  expect(
    runtimeSwitchErrorMessage({ code: "delivery_unresolved", message: "turn" }, (key) => key),
  ).toBe("runtimeSwitch.deliveryUnresolved");
});

it("says whether a refused switch was saved and which change kept the conversation", () => {
  const refused = {
    code: "resume_settings_changed",
    message: "raw daemon text",
    details: { reason: "resume_storage" },
  };
  const cause = "common:resumeRefused.reasons.resume_storage";
  // Refused before the switch was saved: nothing changed, so New session
  // comes only after a switch without a start.
  expect(runtimeSwitchErrorMessage(refused, (key) => key)).toBe(
    `runtimeSwitch.failed ${cause} common:resumeRefused.switchNext`,
  );
  // Saved, but the target runtime's saved conversation refused the start.
  expect(runtimeSwitchStartError(refused, (key) => key)).toBe(
    `savedNotRestarted ${cause} common:resumeRefused.next`,
  );
});

it("says once that a member is stopped when its restart was refused after the stop", () => {
  const translate = (key: string) => key;
  const stopped = {
    code: "resume_settings_changed",
    message: "raw daemon text",
    details: { reason: "resume_settings", previous_runtime_stopped: true },
  };
  // Only the launch found the change: saved, stopped, why and what to do.
  expect(
    savedButRefusedText(stopped, resumeRefusalErrorText(translate, stopped) ?? "", translate),
  ).toBe(
    "common:saved common:resumeRefused.stopped common:resumeRefused.reasons.resume_settings common:resumeRefused.next",
  );
  // Refused before the stop: the member keeps running its old settings.
  const kept = { ...stopped, details: { reason: "resume_settings" } };
  expect(savedButRefusedText(kept, resumeRefusalErrorText(translate, kept) ?? "", translate)).toBe(
    "savedNotRestarted common:resumeRefused.reasons.resume_settings common:resumeRefused.next",
  );
});
