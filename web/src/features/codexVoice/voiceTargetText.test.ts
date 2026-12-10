import { expect, it } from "vite-plus/test";
import type { TFunction } from "i18next";
import { compactGroupTitle, voiceTargetKey, voiceTargetLabel } from "./voiceTargetText";

const t = ((_key: string, options: { group: string; name: string }) =>
  `${options.group} / ${options.name}`) as unknown as TFunction;
const member = {
  kind: "member" as const,
  group_id: "g_release",
  actor_id: "dev",
  name: "开发",
  group_title: "发布组（名字很长，用来看截断的效果）",
};

it("names a member with its Group, whole or with a long Group title clipped", () => {
  expect(voiceTargetLabel(t, { kind: "chet", name: "Chet" })).toBe("Chet");
  expect(voiceTargetLabel(t, member)).toBe("发布组（名字很长，用来看截断的效果） / 开发");
  expect(voiceTargetLabel(t, member, true)).toBe("发布组（名字… / 开发");
  // A Group without a title falls back to its id.
  expect(voiceTargetLabel(t, { ...member, group_title: undefined })).toBe("g_release / 开发");
});

it("clips by characters, not code units, and leaves short titles alone", () => {
  expect(compactGroupTitle("样例组")).toBe("样例组");
  expect(compactGroupTitle("CCCC协作开发")).toBe("CCCC协作…");
  expect(compactGroupTitle("🚀🚀🚀🚀🚀🚀🚀")).toBe("🚀🚀🚀🚀🚀🚀…");
});

it("keys members by Group and id", () => {
  expect(voiceTargetKey(member)).toBe("member|g_release|dev");
  expect(voiceTargetKey({ kind: "chet" })).toBe("chet");
});
