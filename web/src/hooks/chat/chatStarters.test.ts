import { describe, expect, it } from "vite-plus/test";

import type { Actor } from "../../types";
import { starterFits, startersReachForeman } from "./chatStarters";

const lead = { id: "lead", role: "foreman", enabled: true, running: true } as Actor;
const peer = { id: "peer", role: "peer", enabled: true, running: true } as Actor;
const chat = {
  emptyChat: true,
  readOnly: false,
  composerGroupSettled: true,
  destGroupId: "g1",
  selectedGroupId: "g1",
  defaultSendTo: "foreman" as const,
  actorsSettled: true,
  actors: [lead, peer],
};

describe("startersReachForeman", () => {
  it("offers openings in an empty chat whose default recipient is a running foreman", () => {
    expect(startersReachForeman(chat)).toBe(true);
  });

  it.each([
    ["a filtered or loading chat", { emptyChat: false }],
    ["a read-only page", { readOnly: true }],
    ["a composer still switching Groups", { composerGroupSettled: false }],
    ["a message bound for another Group", { destGroupId: "g2" }],
    ["a Group that sends to everyone by default", { defaultSendTo: "broadcast" as const }],
    ["settings that have not loaded", { defaultSendTo: undefined }],
    ["members read from the cache", { actorsSettled: false }],
    ["a stopped foreman beside a running member", { actors: [{ ...lead, running: false }, peer] }],
    ["a disabled foreman", { actors: [{ ...lead, enabled: false }, peer] }],
    ["no members", { actors: [] }],
  ])("offers none for %s", (_name, change) => {
    expect(startersReachForeman({ ...chat, ...change })).toBe(false);
  });
});

describe("starterFits", () => {
  const untouched = {
    composerText: "",
    composerFiles: [],
    replyTarget: null,
    quotedPresentationRef: null,
    quotedVoiceDocumentRef: null,
    toText: "",
    messageMode: "send" as const,
  };

  it("fills an untouched message, with or without a reply requested", () => {
    expect(starterFits(untouched)).toBe(true);
    expect(starterFits({ ...untouched, messageMode: "request_reply" })).toBe(true);
  });

  it.each([
    ["text, even a space", { composerText: " " }],
    ["an attachment", { composerFiles: [new File(["x"], "note.txt")] }],
    ["chosen recipients", { toText: "@all" }],
    ["Mail", { messageMode: "mail" as const }],
  ])("leaves %s alone", (_name, change) => {
    expect(starterFits({ ...untouched, ...change })).toBe(false);
  });
});
