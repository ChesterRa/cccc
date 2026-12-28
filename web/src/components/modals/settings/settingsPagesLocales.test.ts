import { describe, expect, it } from "vite-plus/test";

import enCommon from "../../../i18n/locales/en/common.json";
import jaCommon from "../../../i18n/locales/ja/common.json";
import zhCommon from "../../../i18n/locales/zh/common.json";

// Copy the settings pages render with an English inline fallback. A missing key
// silently shows that English text in every other language.
const copy = (common: Record<string, unknown>) => ({
  chooseFile: common.chooseFile,
  noFileChosen: common.noFileChosen,
});

describe("settings page copy with English fallbacks", () => {
  it("is defined in every locale and translated outside English", () => {
    const en = copy(enCommon);
    expect(en).toEqual({ chooseFile: "Choose File", noFileChosen: "No file chosen" });
    for (const translated of [copy(zhCommon), copy(jaCommon)]) {
      for (const key of Object.keys(en) as (keyof typeof en)[]) {
        expect(typeof translated[key]).toBe("string");
        expect(translated[key]).not.toBe(en[key]);
      }
    }
  });
});
