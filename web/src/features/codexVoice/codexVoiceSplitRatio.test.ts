// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { SPLIT_RATIO_STORAGE_KEY, splitConversationWidth } from "./codexVoiceSplitRatio";

describe("splitConversationWidth", () => {
  afterEach(() => window.localStorage.removeItem(SPLIT_RATIO_STORAGE_KEY));

  it("gives the conversation pane's width at the stored ratio, within the split's limits", () => {
    // 1178px inside the panel's borders: 1170 beside the 8px handle, 1.15 : 1 by default.
    expect(splitConversationWidth(1178)).toBeCloseTo((1170 * 1.15) / 2.15, 6);
    window.localStorage.setItem(SPLIT_RATIO_STORAGE_KEY, "62");
    expect(splitConversationWidth(1178)).toBeCloseTo(1170 * 0.62, 6);
    // The conversation keeps 300px, and the Activity 360px, however the ratio was stored.
    window.localStorage.setItem(SPLIT_RATIO_STORAGE_KEY, "5");
    expect(splitConversationWidth(1178)).toBeCloseTo(300, 6);
    window.localStorage.setItem(SPLIT_RATIO_STORAGE_KEY, "95");
    expect(splitConversationWidth(1178)).toBeCloseTo(1170 - 360, 6);
  });
});
