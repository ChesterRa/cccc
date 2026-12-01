import { describe, expect, it } from "vite-plus/test";
import { secretaryReadinessIssue } from "./secretaryReadiness";

describe("secretaryReadinessIssue", () => {
  it("points a retired runtime to voice settings without its English diagnostic", () => {
    expect(
      secretaryReadinessIssue({
        ready: false,
        readiness_code: "runtime_retired",
        readiness_error: "The cursor runtime has been retired. Choose another runtime in Settings.",
      }),
    ).toEqual({
      code: "runtime_retired",
      titleKey: "voiceSettings.readiness.runtimeRetired",
      hintKey: "voiceSettings.readiness.runtimeRetiredHint",
      action: "settings",
      detail: "",
    });
  });
});
