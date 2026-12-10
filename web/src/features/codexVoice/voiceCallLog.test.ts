import { describe, expect, it } from "vitest";
import {
  appendVoiceCallLog,
  parseSwitchNotice,
  parseVoiceSendOutcome,
  type VoiceCallLogEntry,
} from "./voiceCallLog";

const notice = (revision: number): VoiceCallLogEntry => ({ kind: "switch_notice", revision });
const refusal = (revision: number): VoiceCallLogEntry => ({
  kind: "outcome",
  recipients: [
    { name: "Review", state: "rejected", asked: "Check it.", reason: "turn_spans_switch" },
  ],
  reason: "turn_spans_switch",
  revision,
});

describe("what a request sent", () => {
  it("keeps the whole request, including a limit in its last sentence", () => {
    const asked = `${"Check the release build and list the failing tests. ".repeat(12)}Do not push.`;
    expect(asked.length).toBeGreaterThan(500);
    expect(
      parseVoiceSendOutcome({
        recipients: [{ name: "Review", state: "recorded", asked, group_id: "g1", event_id: "e1" }],
      }),
    ).toEqual({
      kind: "outcome",
      recipients: [
        { name: "Review", state: "recorded", asked, message: { groupId: "g1", eventId: "e1" } },
      ],
    });
  });
});

describe("a sentence spoken across a switch", () => {
  it("is noted only with the host's code and a confirmed revision", () => {
    expect(parseSwitchNotice({ reason: "turn_spans_switch", target_revision: 3 })).toEqual(
      notice(3),
    );
    expect(parseSwitchNotice({ reason: "relay_busy", target_revision: 3 })).toBeNull();
    expect(parseSwitchNotice({ reason: "turn_spans_switch", target_revision: 1.5 })).toBeNull();
    expect(parseSwitchNotice({ reason: "turn_spans_switch" })).toBeNull();
  });

  it("keeps the revision a refusal is tied to", () => {
    expect(
      parseVoiceSendOutcome({ recipients: [], reason: "turn_spans_switch", target_revision: 4 }),
    ).toEqual({ kind: "outcome", recipients: [], reason: "turn_spans_switch", revision: 4 });
  });

  it("is noted once per switch, and the host's refusal takes the note's place", () => {
    const switched: VoiceCallLogEntry = {
      kind: "switched",
      target: { kind: "chet", name: "Chet" },
    };
    let log = appendVoiceCallLog([switched], notice(2));
    log = appendVoiceCallLog(log, notice(2));
    expect(log).toEqual([switched, notice(2)]);
    log = appendVoiceCallLog(log, refusal(2));
    expect(log).toEqual([switched, refusal(2)]);
    // A note that arrives after the refusal adds nothing.
    expect(appendVoiceCallLog(log, notice(2))).toEqual(log);
  });

  it("leaves other results and other switches on their own lines", () => {
    const busy: VoiceCallLogEntry = {
      kind: "outcome",
      recipients: [],
      reason: "relay_busy",
      revision: 2,
    };
    let log = appendVoiceCallLog([], notice(2));
    log = appendVoiceCallLog(log, refusal(3));
    log = appendVoiceCallLog(log, busy);
    expect(log).toEqual([notice(2), refusal(3), busy]);
  });
});
