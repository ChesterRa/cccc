import { describe, expect, it } from "vite-plus/test";

import { CHAT_RESERVED_NAMES, memberDisplayNames } from "../../utils/memberDisplayNames";
import { buildToLabel, computeObligationSummary, getSenderDisplayName } from "./model";

function labelFor(recipients: string[] | undefined): string {
  return buildToLabel({
    hasDestination: false,
    dstGroupId: "",
    dstTo: [],
    groupLabelById: {},
    recipients,
    displayNameMap: new Map([["peer1", "Peer One"]]),
    userLabel: "You",
  });
}

describe("buildToLabel", () => {
  it("falls back to @foreman when recipients are empty", () => {
    expect(labelFor([])).toBe("@foreman");
  });

  it("falls back to @foreman when recipients are missing", () => {
    expect(labelFor(undefined)).toBe("@foreman");
  });

  it("keeps explicit @all recipients", () => {
    expect(labelFor(["@all"])).toBe("@all");
  });

  it("names the Group's user as the message head names them", () => {
    expect(labelFor(["user"])).toBe("You");
    expect(labelFor(["peer1", "user"])).toBe("Peer One, You");
    expect(labelFor(["@user"])).toBe("You");
  });

  it("leaves a user in another Group or instance unnamed as the reader", () => {
    const label = buildToLabel({
      hasDestination: true,
      dstGroupId: "g_remote",
      dstTo: ["user"],
      groupLabelById: {},
      recipients: ["user"],
      displayNameMap: new Map(),
      userLabel: "You",
    });
    expect(label).toBe("user");
  });
});

describe("getSenderDisplayName", () => {
  it("names local members without confusing them with a service or a broadcast", () => {
    const actors = [
      { id: "one", title: "Review" },
      { id: "two", title: "Review" },
      { id: "wide", title: "@all" },
      { id: "helper", title: "Chet" },
      { id: "renamed", title: "New name" },
      { id: "newcomer", title: "Former" },
    ];
    const displayNameMap = memberDisplayNames(actors, CHAT_RESERVED_NAMES);
    const sender = (senderId: string, senderTitle?: string) =>
      getSenderDisplayName({
        senderId,
        senderTitle,
        senderActor: actors.find((a) => a.id === senderId) ?? null,
        actors,
        displayNameMap,
      });
    expect(sender("one", "Review")).toBe("Review · one");
    expect(sender("two")).toBe("Review · two");
    expect(sender("renamed", "Review")).toBe("Review · renamed");
    expect(sender("renamed", "Before")).toBe("Before");
    expect(sender("gone", "Review")).toBe("Review · gone");
    expect(sender("former")).toBe("ID former");
    expect(sender("removed", "@all")).toBe("@all · removed");
    expect(sender("wide", "@all")).toBe("@all · wide");
    expect(sender("helper", "Chet")).toBe("Chet · helper");
    expect(sender("svc:chet", "Chet")).toBe("Chet");
    expect(sender("svc:chet")).toBe("svc:chet");
    expect(sender("connect:peer", "Review")).toBe("Review");
    expect(sender("group_bridge:peer", "Review")).toBe("Review");
  });

  it("keeps a stored destination name independent of this Group's roster", () => {
    const route = {
      dstGroupId: "other",
      dstTo: ["one"],
      recipients: ["one"],
      displayNameMap: new Map([["one", "@all · one"]]),
      groupLabelById: {},
      userLabel: "You",
    };
    expect(buildToLabel({ ...route, hasDestination: false })).toBe("@all · one");
    expect(buildToLabel({ ...route, hasDestination: true })).toBe("one");
    expect(
      buildToLabel({
        ...route,
        hasDestination: true,
        destinationNames: new Map([["one", "Remote"]]),
      }),
    ).toBe("Remote");
  });

  it("replaces a cross-group sender group id with its display name", () => {
    expect(
      getSenderDisplayName({
        actors: [],
        senderId: "g_source::master",
        senderActor: null,
        groupLabelById: { g_source: "wechat-agent" },
        displayNameMap: new Map(),
      }),
    ).toBe("wechat-agent::master");
  });

  it("uses the sender snapshot title for the actor part", () => {
    expect(
      getSenderDisplayName({
        actors: [],
        senderId: "g_source::master",
        senderActor: null,
        senderTitle: "主控",
        groupLabelById: { g_source: "wechat-agent" },
        displayNameMap: new Map(),
      }),
    ).toBe("wechat-agent::主控");
  });

  it("keeps the canonical sender id when the group name is unavailable", () => {
    expect(
      getSenderDisplayName({
        actors: [],
        senderId: "g_source::master",
        senderActor: null,
        groupLabelById: {},
        displayNameMap: new Map(),
      }),
    ).toBe("g_source::master");
  });
});

describe("computeObligationSummary", () => {
  const status = (replied: boolean, cancelled: boolean) => ({
    reply_requested: true,
    replied,
    cancelled,
    delivery_state: "",
  });

  it("counts replies and cancellations separately", () => {
    expect(
      computeObligationSummary({
        hideDirectUserObligationSummary: false,
        obligationStatus: {
          a: status(true, false),
          b: status(false, true),
          c: status(false, false),
        },
      }),
    ).toEqual({ replied: 1, cancelled: 1, total: 3 });
  });

  it("counts a recipient once when stale data reports both outcomes", () => {
    expect(
      computeObligationSummary({
        hideDirectUserObligationSummary: false,
        obligationStatus: { a: status(true, true) },
      }),
    ).toEqual({ replied: 0, cancelled: 1, total: 1 });
  });

  it("has no summary without a requested reply or for a direct user request", () => {
    expect(
      computeObligationSummary({
        hideDirectUserObligationSummary: false,
        obligationStatus: { a: { ...status(false, false), reply_requested: false } },
      }),
    ).toBeNull();
    expect(
      computeObligationSummary({
        hideDirectUserObligationSummary: true,
        obligationStatus: { user: status(false, true) },
      }),
    ).toBeNull();
  });
});
