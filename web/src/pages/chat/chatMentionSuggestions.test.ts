import { describe, expect, it } from "vite-plus/test";

import {
  addComposerTaskMentionSuggestions,
  buildComposerMentionSuggestions,
  getComposerGroupRouteDestination,
  hasComposerGroupRouteToken,
  resolveComposerHashRouting,
  resolveComposerMentionContext,
  type ComposerMentionSuggestion,
} from "./chatMentionSuggestions";

describe("resolveComposerMentionContext", () => {
  const groups = [
    { group_id: "self-agent", title: "Self Agent" },
    { group_id: "g_other", title: "Other" },
  ] as unknown as Parameters<typeof resolveComposerMentionContext>[0]["groups"];

  const ctx = (text: string) => {
    const atIndex = text.lastIndexOf("@");
    return resolveComposerMentionContext({ text, atIndex, selectedGroupId: "g_local", groups });
  };

  it("bare @ at start → selected/local", () => {
    expect(ctx("@")).toEqual({ scope: "selected", mentionTargetGroupId: "" });
  });

  it("@ after plain text → selected/local", () => {
    expect(ctx("hello there @")).toEqual({ scope: "selected", mentionTargetGroupId: "" });
  });

  it("#self-agent @ (valid group, same segment) → destination/target group", () => {
    expect(ctx("ask #self-agent to help @")).toEqual({
      scope: "destination",
      mentionTargetGroupId: "self-agent",
    });
  });

  it("invalid #not-a-group @ → selected/local", () => {
    expect(ctx("#not-a-group @")).toEqual({ scope: "selected", mentionTargetGroupId: "" });
  });

  it("a # on a previous line does not pollute @ on the next line", () => {
    expect(ctx("#self-agent first line\nsecond line @")).toEqual({
      scope: "selected",
      mentionTargetGroupId: "",
    });
  });
});

describe("resolveComposerHashRouting", () => {
  const groups = [
    { group_id: "self-agent", title: "Self Agent" },
    { group_id: "g_other", title: "Other" },
  ] as unknown as Parameters<typeof resolveComposerHashRouting>[0]["groups"];

  it("never sets a cross-group destination even when # matches a real group", () => {
    const routing = resolveComposerHashRouting({
      text: "please contact #self-agent about this",
      selectedGroupId: "g_local",
      groups,
    });
    // Destination stays local: the message is delivered to the local group's
    // agent, never sent directly to the referenced group.
    expect(routing.destGroupId).toBe("g_local");
    expect(routing.destGroupId).not.toBe("self-agent");
  });

  it("surfaces the referenced group as delegation context", () => {
    const routing = resolveComposerHashRouting({
      text: "ping #self-agent",
      selectedGroupId: "g_local",
      groups,
    });
    expect(routing.delegationGroupId).toBe("self-agent");
  });

  it("has no delegation target when the # token matches no real group", () => {
    const routing = resolveComposerHashRouting({
      text: "hello #nobody",
      selectedGroupId: "g_local",
      groups,
    });
    expect(routing.destGroupId).toBe("g_local");
    expect(routing.delegationGroupId).toBe("");
  });
});

describe("buildComposerMentionSuggestions", () => {
  it("builds current-route agent suggestions for @ mentions", () => {
    const items = buildComposerMentionSuggestions({
      kind: "agent",
      filter: "peer",
      recipientActors: [{ id: "peer-1", title: "Peer One", role: "peer" }],
      groups: [],
    });

    expect(items.map((item) => item.value)).toEqual(["peer-1", "@peers"]);
  });

  it("builds group suggestions with description and id metadata for # mentions", () => {
    const items = buildComposerMentionSuggestions({
      kind: "group",
      filter: "sdk",
      recipientActors: [],
      groups: [{ group_id: "g_sdk", title: "cccc-sdk", topic: "SDK integration" }],
    });

    expect(items).toEqual([
      expect.objectContaining({
        kind: "group",
        value: "g_sdk",
        label: "cccc-sdk",
        description: "SDK integration",
        meta: "g_sdk",
      }),
    ]);
  });
});

describe("task options in the # mention menu", () => {
  const groups: ComposerMentionSuggestion[] = [
    { kind: "group", value: "g1", label: "T5 and Release work" },
  ];

  it("puts the five latest active or planned tasks after Group options for bare #", () => {
    const entries = [
      { id: "T080", title: "Completed", status: "done" },
      ...[72, 71, 70, 69, 68, 67].map((id) => ({
        id: `T0${id}`,
        title: "Release work",
        status: id % 2 === 0 ? "active" : "planned",
      })),
    ];
    const items = addComposerTaskMentionSuggestions(groups, "", entries);
    expect(items.map((item) => item.value)).toEqual(["g1", "T072", "T071", "T070", "T069", "T068"]);
  });

  it("puts the exact padded number ahead of prefix matches and keeps matching Groups", () => {
    const entries = [...Array.from({ length: 10 }, (_, index) => `T0${59 - index}`), "T005"].map(
      (id) => ({ id, title: id, status: "active" }),
    );
    const items = addComposerTaskMentionSuggestions(groups, "t5", entries);
    expect(items.map((item) => item.value)).toEqual([
      "T005",
      "T059",
      "T058",
      "T057",
      "T056",
      "T055",
      "T054",
      "T053",
      "g1",
    ]);
  });

  it.each(["T0", "T00", "T5", "T005"])("includes T005 for #%s", (filter) => {
    const entries = [
      { id: "T052", title: "Release", status: "active" },
      { id: "T005", title: "Check the composer", status: "planned" },
    ];
    expect(
      addComposerTaskMentionSuggestions(groups, filter, entries).map((item) => item.value),
    ).toContain("T005");
  });

  it("matches title text case-insensitively and leaves a digits-only # alone", () => {
    const entries = [
      { id: "T233", title: "Check 233 for Release", status: "done" },
      { id: "T081", title: "Fix the composer", status: "planned" },
    ];
    expect(
      addComposerTaskMentionSuggestions(groups, "release", entries).map((item) => item.value),
    ).toEqual(["g1", "T233"]);
    expect(addComposerTaskMentionSuggestions(groups, "233", entries)).toBe(groups);
  });
});

describe("hasComposerGroupRouteToken", () => {
  it("keeps a destination group active only while its # route token remains", () => {
    const groups = [{ group_id: "g_sdk", title: "cccc-sdk", topic: "SDK integration" }];

    expect(
      hasComposerGroupRouteToken({
        text: "#cccc-sdk @foreman ",
        destGroupId: "g_sdk",
        selectedGroupId: "g_current",
        groups,
      }),
    ).toBe(true);
    expect(
      hasComposerGroupRouteToken({
        text: "@foreman ",
        destGroupId: "g_sdk",
        selectedGroupId: "g_current",
        groups,
      }),
    ).toBe(false);
  });

  it("does not treat partial issue-style hashes as group route tokens", () => {
    expect(
      hasComposerGroupRouteToken({
        text: "参考 #g_sdk-issue @foreman",
        destGroupId: "g_sdk",
        selectedGroupId: "g_current",
        groups: [{ group_id: "g_sdk", title: "cccc-sdk" }],
      }),
    ).toBe(false);
  });
});

describe("getComposerGroupRouteDestination", () => {
  const groups = [
    { group_id: "g_first", title: "first-group" },
    { group_id: "g_second", title: "second-group" },
  ];

  it("uses the last complete #group route token as the destination", () => {
    expect(
      getComposerGroupRouteDestination({
        text: "#first-group @foreman #second-group @peer ",
        selectedGroupId: "g_current",
        groups,
      }),
    ).toBe("g_second");
  });

  it("returns to the previous #group route when the later route is removed", () => {
    expect(
      getComposerGroupRouteDestination({
        text: "#first-group @foreman ",
        selectedGroupId: "g_current",
        groups,
      }),
    ).toBe("g_first");
  });

  it("falls back to the selected group when no complete #group route remains", () => {
    expect(
      getComposerGroupRouteDestination({ text: "@foreman ", selectedGroupId: "g_current", groups }),
    ).toBe("g_current");
  });
});
