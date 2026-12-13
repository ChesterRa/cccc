import { memberDisplayNames } from "../../utils/memberDisplayNames";
import { expect, it } from "vite-plus/test";
import {
  canJoinGroupTerminal,
  inviteeName,
  latestWriteKey,
  parseGroupTerminalCollaboration,
} from "./groupTerminalCollaborationModel";

it("reads the daemon's collaboration state and ignores what it does not know", () => {
  const state = parseGroupTerminalCollaboration({
    rev: 4,
    invited: { kind: "chet" },
    paused: true,
    lock: { request_id: "r1", reason: "migrate", minutes: 5, expires_at_ms: null, held: false },
    interrupted_paste_id: "12",
    recent_writes: [
      { at_ms: 2, action: "keys", text: "C-c", result: "uncertain" },
      { at_ms: 1, action: "delete", text: "x", result: "written" },
      { at_ms: 1, action: "run", text: "refused", result: "not_written" },
      "junk",
    ],
  });
  expect(state).toEqual({
    rev: 4,
    invited: { kind: "chet" },
    paused: true,
    lock: { request_id: "r1", reason: "migrate", minutes: 5, expires_at_ms: 0, held: false },
    interrupted_paste_id: "12",
    recent_writes: [{ at_ms: 2, action: "keys", text: "C-c", result: "uncertain" }],
  });
  expect(parseGroupTerminalCollaboration(null)).toBeNull();
  expect(parseGroupTerminalCollaboration([])).toBeNull();
  expect(
    parseGroupTerminalCollaboration({ invited: { kind: "member", actor_id: "" }, lock: {} }),
  ).toMatchObject({ rev: 0, invited: null, lock: null, recent_writes: [] });
});

it("names the invited agent as the user knows it", () => {
  const members = memberDisplayNames(
    [{ id: "peer", title: "Reviewer" }, { id: "plain" }],
    ["Chet"],
  );
  const state = (invited: unknown) => parseGroupTerminalCollaboration({ invited });
  expect(inviteeName(state({ kind: "member", actor_id: "peer" }), members, "Chet")).toBe(
    "Reviewer",
  );
  expect(inviteeName(state({ kind: "member", actor_id: "plain" }), members, "Chet")).toBe("plain");
  expect(inviteeName(state({ kind: "member", actor_id: "gone" }), members, "Chet")).toBe("gone");
  expect(inviteeName(state({ kind: "chet" }), members, "Chet")).toBe("Chet");
  expect(inviteeName(state(null), members, "Chet")).toBeNull();
  expect(inviteeName(null, members, "Chet")).toBeNull();
});

it("adds the full ID only to member names that collide with another choice or Chet", () => {
  const names = memberDisplayNames(
    [
      { id: "east", title: " Review  team " },
      { id: "west", title: "review team" },
      { id: "chet" },
      { id: "writer", title: "  " },
      { id: "other", title: "Writer" },
      { id: "unique", title: "Editor" },
    ],
    ["Chet"],
  );
  expect([...names.values()]).toEqual([
    "Review team · east",
    "review team · west",
    "ID chet",
    "ID writer",
    "Writer · other",
    "Editor",
  ]);
});

it("tells a new latest input from the same one", () => {
  const state = (writes: unknown[]) => parseGroupTerminalCollaboration({ recent_writes: writes });
  const ls = { at_ms: 1, action: "run", text: "ls", result: "written" };
  expect(latestWriteKey(state([ls]))).toBe(latestWriteKey(state([ls])));
  expect(latestWriteKey(state([{ ...ls, at_ms: 2 }, ls]))).not.toBe(latestWriteKey(state([ls])));
  expect(latestWriteKey(state([]))).toBe("");
});

it("offers only members the daemon would accept", () => {
  const member = { id: "peer", running: true };
  expect(canJoinGroupTerminal(member)).toBe(true);
  expect(canJoinGroupTerminal({ ...member, running: false })).toBe(false);
  expect(canJoinGroupTerminal({ ...member, enabled: false })).toBe(false);
  expect(canJoinGroupTerminal({ ...member, external_session_kind: "device" })).toBe(false);
  expect(canJoinGroupTerminal({ ...member, external_session_kind: "local" })).toBe(true);
  expect(canJoinGroupTerminal({ ...member, runtime: "grok_web_model" })).toBe(false);
});
