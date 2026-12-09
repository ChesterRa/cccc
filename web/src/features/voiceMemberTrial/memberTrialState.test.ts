import { describe, expect, it } from "vite-plus/test";
import { isMemberTrialPage, memberTrialAllowed } from "./memberTrialGate";
import {
  deliveryFromObligation,
  EMPTY_TRIAL,
  memberTrialReducer,
  receiptStatusKey,
  type TrialAction,
  type TrialMember,
  type TrialState,
} from "./memberTrialState";

const alpha: TrialMember = { id: "alpha", title: "Alpha", generation: "g-a" };
const beta: TrialMember = { id: "beta", title: "Beta", generation: "g-b" };

function run(actions: TrialAction[], from: TrialState = EMPTY_TRIAL): TrialState {
  return actions.reduce(memberTrialReducer, from);
}

const begin: TrialAction = { type: "begin", generation: "gen-1", groupId: "g1" };
const said = (phase: "started" | "partial", turnId?: string): TrialAction => ({
  type: "speech",
  event: { generation: "gen-1", phase, ...(turnId ? { turnId } : {}) },
});
const final = (turnId: string | undefined, text: string | null): TrialAction => ({
  type: "speech",
  event: { generation: "gen-1", phase: "final", ...(turnId ? { turnId } : {}), text },
});

describe("member voice trial state", () => {
  it("offers a finished segment to the member current when it began", () => {
    const state = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "run the tests"),
    ]);
    expect(state.draft).toEqual({
      turnId: "t1",
      text: "run the tests",
      recipient: alpha,
      choose: null,
    });
  });

  it("keeps the first member for a turn whose id arrives late, unless the user switched meanwhile", () => {
    // Codex: an id-less fragment first, then the turn id, then the final.
    const kept = run([
      begin,
      { type: "target", member: alpha },
      said("partial"),
      said("started", "t1"),
      final("t1", "hello"),
    ]);
    expect(kept.draft?.recipient).toEqual(alpha);
    const switched = run([
      begin,
      { type: "target", member: alpha },
      said("partial"),
      { type: "target", member: beta },
      said("started", "t1"),
      final("t1", "hello"),
    ]);
    expect(switched.draft).toMatchObject({ recipient: null, choose: "switched" });
  });

  it("asks for a recipient when nothing was heard before the final or nobody was selected", () => {
    expect(run([begin, { type: "target", member: alpha }, final("t1", "hi")]).draft?.choose).toBe(
      "unseen",
    );
    expect(run([begin, said("started", "t1"), final("t1", "hi")]).draft?.choose).toBe("no_target");
  });

  it("offers each turn once and only shows finals it cannot send", () => {
    const state = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "one"),
      final("t1", "one again"),
      final(undefined, "no id"),
      final("t2", null),
      final("t3", "   "),
    ]);
    expect(state.draft?.text).toBe("one");
    // What cannot be confirmed stays readable for copying; a clipped final has no text left.
    expect(state.notes).toEqual([
      { turnId: "t2", reason: "too_long" },
      { turnId: null, reason: "no_id", text: "no id" },
    ]);
    // Every ended turn counts as seen, an empty one too, so nothing late reopens it.
    expect(state.seen).toEqual(["t1", "t2", "t3"]);
  });

  it("keeps one open confirmation; a later final is only shown", () => {
    const state = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "one"),
      said("started", "t2"),
      final("t2", "two"),
    ]);
    expect(state.draft?.turnId).toBe("t1");
    expect(state.notes[0]).toEqual({ turnId: "t2", reason: "busy", text: "two" });
  });

  it("turns one confirmation into one receipt, and a second click into nothing", () => {
    const ready = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "run it"),
    ]);
    const once = run(
      [
        { type: "confirm", clientId: "c1" },
        { type: "confirm", clientId: "c2" },
      ],
      ready,
    );
    expect(once.draft).toBeNull();
    expect(once.receipts).toEqual([
      expect.objectContaining({
        clientId: "c1",
        groupId: "g1",
        recipient: alpha,
        text: "run it",
        submit: "submitting",
      }),
    ]);
  });

  it("settles from the record or the answer, whichever comes first, and keeps lost answers unknown", () => {
    const sent = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "x"),
      { type: "confirm", clientId: "c1" },
    ]);
    const recordFirst = run(
      [
        { type: "recorded", clientId: "c1", eventId: "e1" },
        { type: "send_failed", clientId: "c1", unknown: true },
      ],
      sent,
    );
    expect(recordFirst.receipts[0]).toMatchObject({ submit: "submitted", eventId: "e1" });
    const lost = run([{ type: "send_failed", clientId: "c1", unknown: true }], sent);
    expect(lost.receipts[0].submit).toBe("unknown");
    expect(receiptStatusKey(lost.receipts[0])).toBe("unknown");
    const found = run([{ type: "recorded", clientId: "c1", eventId: "e1" }], lost);
    expect(found.receipts[0]).toMatchObject({ submit: "submitted", eventId: "e1" });
    const refused = run([{ type: "send_failed", clientId: "c1", unknown: false }], sent);
    expect(receiptStatusKey(refused.receipts[0])).toBe("failed");
  });

  it("reports delivery and replies for the original recipient after a switch", () => {
    const sent = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "x"),
      { type: "confirm", clientId: "c1" },
      { type: "sent", clientId: "c1", eventId: "e1" },
      { type: "target", member: beta },
    ]);
    const delivered = run(
      [{ type: "delivery", eventId: "e1", recipientId: "alpha", delivery: "terminal_written" }],
      sent,
    );
    expect(receiptStatusKey(delivered.receipts[0])).toBe("terminal");
    const ignored = run([{ type: "replied", eventId: "e1", recipientId: "beta" }], delivered);
    expect(ignored.receipts[0].replied).toBe(false);
    const replied = run([{ type: "replied", eventId: "e1", recipientId: "alpha" }], delivered);
    expect(receiptStatusKey(replied.receipts[0])).toBe("replied");
    expect(replied.target).toEqual(beta);
  });

  it("drops unconfirmed segments when the Group leaves view, and starts each call clean", () => {
    const sent = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "x"),
      { type: "confirm", clientId: "c1" },
      said("started", "t2"),
    ]);
    const away = run([{ type: "visible", groupId: "other" }], sent);
    expect(away).toMatchObject({ away: true, inFlight: {}, draft: null });
    expect(run([final("t2", "late")], away).draft).toBeNull();
    expect(run([{ type: "confirm", clientId: "c9" }], away).receipts).toHaveLength(1);
    const back = run(
      [{ type: "visible", groupId: "g1" }, said("started", "t3"), final("t3", "again")],
      away,
    );
    expect(back.draft?.recipient).toEqual(alpha);
    expect(back.receipts).toHaveLength(1);
    // What the call sent stays in the Group; the next call has no member and no receipts.
    expect(run([{ type: "end" }], back)).toEqual(EMPTY_TRIAL);
    const next = run([{ ...begin, generation: "gen-2" }], back);
    expect(next).toMatchObject({ generation: "gen-2", target: null, receipts: [], draft: null });
  });

  it("keeps Codex's id-less transcript inside the turn it belongs to", () => {
    // turn.created(t1), an id-less transcript, the final; then a switch before the next turn.
    const state = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      said("partial"),
      final("t1", "first"),
      { type: "cancel" },
      { type: "target", member: beta },
      said("started", "t2"),
      final("t2", "second"),
    ]);
    expect(state.anonymous).toBeNull();
    expect(state.draft).toMatchObject({ turnId: "t2", recipient: beta, choose: null });
  });

  it("ignores anything that arrives late for a turn that already ended", () => {
    // The next turn's transcript arrives before its id; the user switches; t1's final repeats.
    const state = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "first"),
      { type: "cancel" },
      said("partial"),
      { type: "target", member: beta },
      final("t1", "first"),
      said("partial", "t1"),
      said("started", "t2"),
      final("t2", "second"),
    ]);
    expect(state.inFlight).toEqual({});
    expect(state.draft).toMatchObject({ turnId: "t2", recipient: null, choose: "switched" });
  });

  it("opens a segment for Grok's id-less start even while the previous transcript is pending", () => {
    // speech_started, t1 transcribed late; the next utterance starts; then the user switches.
    const state = run([
      begin,
      { type: "target", member: alpha },
      said("started"),
      said("partial", "t1"),
      said("started"),
      { type: "target", member: beta },
      final("t1", "first"),
      { type: "cancel" },
      said("partial", "t2"),
      final("t2", "second"),
    ]);
    expect(state.draft).toMatchObject({ turnId: "t2", recipient: null, choose: "switched" });
  });

  it("never moves delivery back once later evidence has been shown", () => {
    const sent = run([
      begin,
      { type: "target", member: alpha },
      said("started", "t1"),
      final("t1", "x"),
      { type: "confirm", clientId: "c1" },
      { type: "sent", clientId: "c1", eventId: "e1" },
    ]);
    const delivery = (value: "none" | "queued" | "accepted" | "channel_accepted" | "failed") =>
      ({ type: "delivery", eventId: "e1", recipientId: "alpha", delivery: value }) as const;
    const shown = run([delivery("queued"), delivery("channel_accepted")], sent);
    expect(
      run([delivery("queued"), delivery("none"), delivery("accepted")], shown).receipts[0],
    ).toMatchObject({ delivery: "channel_accepted" });
    expect(run([delivery("failed"), delivery("accepted")], sent).receipts[0].delivery).toBe(
      "accepted",
    );
  });

  it("ignores speech from another call generation", () => {
    const state = run([
      begin,
      { type: "target", member: alpha },
      { type: "speech", event: { generation: "old", phase: "final", turnId: "t1", text: "stale" } },
    ]);
    expect(state.draft).toBeNull();
  });

  it("reads delivery the way the recipients dialog does", () => {
    expect(
      deliveryFromObligation({ delivery_state: "accepted", delivery_evidence: "channel_accepted" }),
    ).toBe("channel_accepted");
    expect(
      deliveryFromObligation({ delivery_state: "accepted", delivery_evidence: "terminal_written" }),
    ).toBe("terminal_written");
    expect(deliveryFromObligation({ delivery_state: "accepted" })).toBe("accepted");
    expect(deliveryFromObligation({ delivery_state: "claimed" })).toBe("queued");
    expect(deliveryFromObligation({ delivery_state: "ambiguous" })).toBe("uncertain");
    expect(deliveryFromObligation({ delivery_state: "failed" })).toBe("failed");
    expect(deliveryFromObligation(undefined)).toBe("none");
  });
});

describe("member voice trial gate", () => {
  it("shows the trial only on a page opened with the parameter", () => {
    expect(isMemberTrialPage("?voice_member_trial=1")).toBe(true);
    expect(isMemberTrialPage("?group=g1&voice_member_trial=1")).toBe(true);
    expect(isMemberTrialPage("")).toBe(false);
    expect(isMemberTrialPage("?voice_member_trial=0")).toBe(false);
    expect(isMemberTrialPage("?voice_member_trial=true")).toBe(false);
  });
});

describe("member voice trial permission", () => {
  const allowed = { page: true, voiceAllowed: true, webModeKnown: true, isWebAdmin: true };
  it("needs the parameter, voice and a confirmed administrator together", () => {
    expect(memberTrialAllowed(allowed)).toBe(true);
    expect(memberTrialAllowed({ ...allowed, page: false })).toBe(false);
    expect(memberTrialAllowed({ ...allowed, isWebAdmin: false })).toBe(false);
    expect(memberTrialAllowed({ ...allowed, isWebAdmin: null })).toBe(false);
    expect(memberTrialAllowed({ ...allowed, voiceAllowed: false })).toBe(false);
    expect(memberTrialAllowed({ ...allowed, webModeKnown: false })).toBe(false);
  });
});
