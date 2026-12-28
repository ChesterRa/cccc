import { describe, expect, it } from "vite-plus/test";
import type { RuntimeInfo } from "../../types";
import { groupUndetected, runtimeSelectorItems } from "./runtimeSelectorModel";

describe("runtimeSelectorItems", () => {
  const items = (runtimes: RuntimeInfo[]) =>
    runtimeSelectorItems({
      runtimes,
      status: "ready",
      allowUndetected: false,
      notDetectedGroup: "notDetected",
      detectionLabel: (key) => key,
    });

  it("sorts each group by name and keeps Custom last among the detected runtimes", () => {
    const list = items([
      { name: "codex", available: true } as RuntimeInfo,
      { name: "claude", available: true } as RuntimeInfo,
      { name: "amp", available: true } as RuntimeInfo,
      { name: "cline", available: false } as RuntimeInfo,
      { name: "auggie", available: false } as RuntimeInfo,
    ]);
    const detected = list.filter((item) => !item.group).map((item) => item.value);
    const missing = list.filter((item) => item.group).map((item) => item.value);
    expect(detected.at(-1)).toBe("custom");
    expect(detected.indexOf("amp")).toBeLessThan(detected.indexOf("claude"));
    expect(detected.indexOf("claude")).toBeLessThan(detected.indexOf("codex"));
    expect(missing.indexOf("auggie")).toBeLessThan(missing.indexOf("cline"));
    expect(list.findIndex((item) => item.group)).toBeGreaterThan(detected.length - 1);
    const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: "base" });
    for (const labels of [
      list.filter((item) => !item.group && item.value !== "custom").map((item) => item.label),
      list.filter((item) => item.group).map((item) => item.label),
    ]) {
      expect(labels).toEqual([...labels].sort(byName));
    }
  });

  it("keeps a retired current value first and unselectable, and never offers it otherwise", () => {
    const list = runtimeSelectorItems({
      value: "cursor",
      runtimes: [{ name: "codex", available: true } as RuntimeInfo],
      status: "ready",
      allowedRuntimes: ["codex"],
      allowUndetected: false,
      notDetectedGroup: "notDetected",
      detectionLabel: (key) => key,
    });
    expect(list[0]).toMatchObject({
      value: "cursor",
      label: "Cursor CLI",
      description: "retiredOption",
      disabled: true,
    });
    expect(list.map((item) => item.value)).toEqual(["cursor", "codex"]);
    expect(items([]).some((item) => item.value === "cursor")).toBe(false);
  });

  it("shows two states only where the daemon checks the two modes separately", () => {
    const both = { default: true, acp: false };
    const list = items([
      { name: "vibe", available: true, mode_availability: both } as RuntimeInfo,
      {
        name: "antigravity",
        available: true,
        mode_availability: { default: true, acp: true },
      } as RuntimeInfo,
      {
        name: "qoder",
        available: true,
        mode_availability: { default: true, acp: true },
      } as RuntimeInfo,
      {
        name: "kimi",
        available: true,
        mode_availability: { default: true, acp: true },
      } as RuntimeInfo,
    ]);
    const description = (value: string) => list.find((item) => item.value === value)?.description;
    expect(description("vibe")).toBe("TUI: detected · ACP: missing");
    expect(description("antigravity")).toBeUndefined();
    expect(description("qoder")).toBeUndefined();
    expect(description("kimi")).toBeUndefined();
    expect(list.find((item) => item.value === "qoder")?.label).toBe("Qoder CLI");
    expect(list.find((item) => item.value === "vibe")?.label).toBe("Mistral Vibe");
  });

  it("does not offer a missing Antigravity, whose ACP mode also runs agy", () => {
    const antigravity = items([
      {
        name: "antigravity",
        available: false,
        mode_availability: { default: false, acp: false },
      } as RuntimeInfo,
    ]).find((item) => item.value === "antigravity");
    expect(antigravity?.group).toBe("notDetected");
    expect(antigravity?.disabled).toBe(true);
  });
});

describe("groupUndetected", () => {
  const list = [
    { value: "codex", label: "Codex CLI" },
    { value: "claude", label: "Claude Code" },
    { value: "vibe", label: "Mistral Vibe (ACP)" },
    { value: "auggie", label: "Auggie (Augment) (ACP)" },
  ];
  const host = [
    { name: "claude", available: true },
    { name: "codex", available: false },
    { name: "auggie", available: false },
    // Its terminal program is there, but not the one an ACP session starts.
    { name: "vibe", available: true, mode_availability: { default: true, acp: false } },
  ] as unknown as RuntimeInfo[];

  it("puts what the host has first and leaves the rest open to choose", () => {
    expect(groupUndetected(list, host, "ready", "Not detected")).toEqual([
      { value: "claude", label: "Claude Code" },
      { value: "auggie", label: "Auggie (Augment) (ACP)", group: "Not detected" },
      { value: "codex", label: "Codex CLI", group: "Not detected" },
      { value: "vibe", label: "Mistral Vibe (ACP)", group: "Not detected" },
    ]);
    const acp = [{ ...host[3], mode_availability: { default: false, acp: true } }] as RuntimeInfo[];
    const vibe = groupUndetected(list, acp, "ready", "Not detected").at(-1);
    expect(vibe).toEqual({ value: "vibe", label: "Mistral Vibe (ACP)" });
  });

  it.each(["idle", "loading", "error"] as const)(
    "claims nothing is missing while detection is %s",
    (status) => {
      const items = groupUndetected(list, host, status, "Not detected");
      expect(items.some((item) => item.group)).toBe(false);
      expect(items).toHaveLength(list.length);
    },
  );
});
