import { expect, it } from "vite-plus/test";
import {
  aggregatePendingIndicator,
  pendingIndicator,
  pendingIndicatorStatusLabel,
  pendingIndicatorSummaryLabel,
} from "./indicator";

it("never represents an unknown or stale count as a certain zero", () => {
  expect(pendingIndicator(undefined)?.text).toBe("?");
  expect(pendingIndicator({ state: "stale", pending: 0 })?.text).toBe("?");
  expect(pendingIndicator({ state: "stale", pending: 3 })?.text).toBe("~3");
  expect(pendingIndicator({ state: "fresh", pending: 0 })).toBeNull();
  expect(pendingIndicator({ state: "fresh", pending: 101 })?.text).toBe("99+");
});

it("only sums known counts and keeps unknown Groups visible", () => {
  const summaries = {
    a: { state: "fresh" as const, pending: 2 },
    b: { state: "unknown" as const, pending: null },
  };
  expect(aggregatePendingIndicator(summaries, ["a", "b"])?.text).toBe("2+?");
  expect(aggregatePendingIndicator(summaries, ["b"])?.text).toBe("?");
  expect(aggregatePendingIndicator(summaries, ["a", "a"])?.text).toBe("2");
  expect(aggregatePendingIndicator(summaries, [])).toBeNull();
});

it("shows no badge for a count that has not been read yet", () => {
  const unread = { state: "unknown" as const, pending: null, unread: true };
  expect(pendingIndicator(unread)).toBeNull();
  expect(aggregatePendingIndicator({ a: unread, b: unread }, ["a", "b"])).toBeNull();
  // One Group's count stands by itself, but is not yet everyone's.
  const known = { state: "fresh" as const, pending: 2 };
  expect(pendingIndicator(known)?.text).toBe("2");
  expect(aggregatePendingIndicator({ a: known, b: unread }, ["a", "b"])).toBeNull();
});

it("says when the running daemon cannot give a count, still without a zero", () => {
  const unsupported = { state: "unknown" as const, pending: null, daemonUnsupported: true };
  expect(pendingIndicator(unsupported)).toEqual({
    text: "?",
    state: "unknown",
    count: null,
    daemonUnsupported: true,
  });
  expect(pendingIndicator({ state: "unknown", pending: null })?.daemonUnsupported).toBeUndefined();
  const summaries = { a: { state: "fresh" as const, pending: 2 }, b: unsupported };
  expect(aggregatePendingIndicator(summaries, ["a", "b"])).toEqual({
    text: "2+?",
    state: "unknown",
    count: null,
    daemonUnsupported: true,
  });
  expect(aggregatePendingIndicator(summaries, ["a"])?.daemonUnsupported).toBeUndefined();
});

it("distinguishes needs-user, Chet-handling, and unknown unattended states without counting unknown as user work", () => {
  const withChetOnly = {
    state: "fresh" as const,
    pending: 2,
    unattended: { state: "fresh" as const, needsUser: 0, withChet: 2, unknown: 0 },
  };
  expect(pendingIndicator(withChetOnly)).toMatchObject({
    text: "2",
    state: "fresh",
    tone: "chet",
    withChetCount: 2,
  });

  const handedBack = {
    state: "fresh" as const,
    pending: 3,
    unattended: { state: "fresh" as const, needsUser: 1, withChet: 2, unknown: 0 },
  };
  expect(pendingIndicator(handedBack)).toMatchObject({
    text: "1",
    state: "fresh",
    tone: "attention",
    needsUserCount: 1,
    withChetCount: 2,
  });

  const userPlusUnknown = {
    state: "fresh" as const,
    pending: 3,
    unattended: { state: "fresh" as const, needsUser: 1, withChet: 1, unknown: 1 },
  };
  expect(pendingIndicator(userPlusUnknown)).toMatchObject({
    text: "1+?",
    state: "fresh",
    tone: "attention",
    needsUserCount: 1,
    unknownCount: 1,
  });

  const unknownOnly = {
    state: "fresh" as const,
    pending: 2,
    unattended: { state: "fresh" as const, needsUser: 0, withChet: 1, unknown: 1 },
  };
  expect(pendingIndicator(unknownOnly)).toMatchObject({
    text: "?",
    state: "unknown",
    count: null,
    tone: "unknown",
  });

  const breakdownUnknown = {
    state: "fresh" as const,
    pending: 4,
    unattended: { state: "unknown" as const, needsUser: null, withChet: null, unknown: null },
  };
  expect(pendingIndicator(breakdownUnknown)).toMatchObject({
    text: "?",
    state: "unknown",
    count: null,
    tone: "unknown",
  });
});

it("keeps all four stale unattended quadrants subdued when no user action was confirmed", () => {
  expect(
    pendingIndicator({
      state: "stale",
      pending: 2,
      unattended: { state: "fresh", needsUser: 2, withChet: 0, unknown: 0 },
    }),
  ).toMatchObject({ text: "~2", state: "stale", tone: "attention" });
  expect(
    pendingIndicator({
      state: "stale",
      pending: 3,
      unattended: { state: "fresh", needsUser: 1, withChet: 1, unknown: 1 },
    }),
  ).toMatchObject({ text: "~1+?", state: "stale", tone: "attention" });
  expect(
    pendingIndicator({
      state: "stale",
      pending: 2,
      unattended: { state: "fresh", needsUser: 0, withChet: 1, unknown: 1 },
    }),
  ).toMatchObject({ text: "?", state: "stale", tone: "unknown" });
  expect(
    pendingIndicator({
      state: "stale",
      pending: 2,
      unattended: { state: "fresh", needsUser: 0, withChet: 2, unknown: 0 },
    }),
  ).toMatchObject({ text: "~2", state: "stale", tone: "chet" });
  expect(
    pendingIndicator({
      state: "stale",
      pending: 2,
      unattended: { state: "unknown", needsUser: null, withChet: null, unknown: null },
    }),
  ).toMatchObject({ text: "?", state: "stale", tone: "unknown" });
});

it("aggregates unattended Groups without counting unknown breakdown items as needs-user", () => {
  const summaries = {
    chetOnly: {
      state: "fresh" as const,
      pending: 2,
      unattended: { state: "fresh" as const, needsUser: 0, withChet: 2, unknown: 0 },
    },
    unknownBreakdown: {
      state: "fresh" as const,
      pending: 5,
      unattended: { state: "unknown" as const, needsUser: null, withChet: null, unknown: null },
    },
    needsUser: {
      state: "fresh" as const,
      pending: 3,
      unattended: { state: "fresh" as const, needsUser: 1, withChet: 2, unknown: 0 },
    },
    legacy: { state: "fresh" as const, pending: 2 },
  };
  expect(aggregatePendingIndicator(summaries, ["chetOnly"])).toMatchObject({
    text: "2",
    tone: "chet",
  });
  expect(aggregatePendingIndicator(summaries, ["chetOnly", "unknownBreakdown"])).toMatchObject({
    text: "?",
    tone: "unknown",
    needsUserCount: 0,
  });
  expect(aggregatePendingIndicator(summaries, ["needsUser", "unknownBreakdown"])).toMatchObject({
    text: "1+?",
    tone: "attention",
    needsUserCount: 1,
  });
  expect(aggregatePendingIndicator(summaries, ["legacy", "chetOnly"])).toMatchObject({
    text: "2",
    tone: "attention",
    needsUserCount: 2,
    withChetCount: 2,
  });
});

it("keeps aggregate outer-unknown and stale summaries in attention tone with original labels under unattended mode", () => {
  const staleSummaries = {
    staleGroup: {
      state: "stale" as const,
      pending: 2,
      unattended: { state: "fresh" as const, needsUser: 2, withChet: 0, unknown: 0 },
    },
    quietGroup: {
      state: "fresh" as const,
      pending: 0,
      unattended: { state: "fresh" as const, needsUser: 0, withChet: 0, unknown: 0 },
    },
  };
  const aggregate = aggregatePendingIndicator(staleSummaries, ["staleGroup", "quietGroup"])!;
  expect(aggregate).toEqual({ text: "?", state: "unknown", count: null, tone: "attention" });
  const t = (key: string, opts?: Record<string, unknown>) =>
    opts ? `${key}:${JSON.stringify(opts)}` : key;
  expect(pendingIndicatorStatusLabel(t, aggregate)).toBe("pendingRepliesUnknown");
  expect(pendingIndicatorSummaryLabel(t, aggregate)).toBe('pendingRepliesIndicator:{"value":"?"}');

  // Only breakdown-level uncertainty (outer fresh) stays subdued.
  const breakdownOnly = aggregatePendingIndicator(
    {
      a: {
        state: "fresh",
        pending: 1,
        unattended: { state: "unknown", needsUser: null, withChet: null, unknown: null },
      },
      b: staleSummaries.quietGroup,
    },
    ["a", "b"],
  )!;
  expect(breakdownOnly).toMatchObject({ text: "?", state: "unknown", tone: "unknown" });
  expect(pendingIndicatorSummaryLabel(t, breakdownOnly)).toBe("pendingRepliesUnattendedUnknown");
});

const task = (taskId: string) => ({
  taskId,
  title: `Task ${taskId}`,
  assignee: "peer",
  assigneeName: "peer",
  rev: 1,
  instructions: ["a".repeat(32)],
});
const tasks = (count: number, state: "fresh" | "stale" = "fresh") => ({
  state,
  count,
  items: Array.from({ length: count }, (_, index) => task(`T${index + 1}`)),
});
const tasksUnknown = { state: "unknown" as const, count: null, items: null };

it("counts tasks handed to the user as needing the user, on top of the requests", () => {
  // No requests: the tasks alone.
  expect(pendingIndicator({ state: "fresh", pending: 0, tasks: tasks(2) })).toMatchObject({
    text: "2",
    state: "fresh",
    count: 2,
    tone: "attention",
  });
  // Requests and tasks add up.
  expect(pendingIndicator({ state: "fresh", pending: 3, tasks: tasks(2) })?.text).toBe("5");
  // No tasks, or a daemon that does not list them: the requests as before.
  expect(pendingIndicator({ state: "fresh", pending: 3, tasks: tasks(0) })?.text).toBe("3");
  expect(pendingIndicator({ state: "fresh", pending: 0, tasks: tasks(0) })).toBeNull();
  expect(pendingIndicator({ state: "fresh", pending: 3 })?.text).toBe("3");
});

it("adds tasks only to what needs the user, not to what Chet handles", () => {
  const summary = {
    state: "fresh" as const,
    pending: 3,
    unattended: { state: "fresh" as const, needsUser: 1, withChet: 2, unknown: 0 },
    tasks: tasks(2),
  };
  expect(pendingIndicator(summary)).toMatchObject({
    text: "3",
    tone: "attention",
    needsUserCount: 3,
    withChetCount: 2,
  });
  // Only Chet's requests before: the tasks still need the user.
  const chetOnly = {
    ...summary,
    unattended: { state: "fresh" as const, needsUser: 0, withChet: 3, unknown: 0 },
  };
  expect(pendingIndicator(chetOnly)).toMatchObject({ text: "2", tone: "attention" });
});

it("never lets one side that cannot be read pass for zero", () => {
  // Tasks unreadable, requests confirmed: the known part and a question mark.
  expect(pendingIndicator({ state: "fresh", pending: 2, tasks: tasksUnknown })).toMatchObject({
    text: "2+?",
    state: "unknown",
    count: null,
  });
  // Tasks unreadable, no requests: nothing confirmed.
  expect(pendingIndicator({ state: "fresh", pending: 0, tasks: tasksUnknown })?.text).toBe("?");
  // Requests unreadable, tasks confirmed: the tasks still show.
  expect(pendingIndicator({ state: "unknown", pending: null, tasks: tasks(1) })).toMatchObject({
    text: "1+?",
    state: "unknown",
    count: null,
  });
  // A failed refresh leaves both as they were, marked.
  expect(pendingIndicator({ state: "stale", pending: 2, tasks: tasks(1, "stale") })).toMatchObject({
    text: "~3",
    state: "stale",
  });
  expect(
    pendingIndicator({ state: "unknown", pending: null, tasks: tasks(1, "stale") })?.text,
  ).toBe("~1+?");
});

it("shows a failed refresh of no requests and some tasks as about that many, like stale requests", () => {
  // The last read had no requests and one task: about one, as three stale requests show "~3".
  const unattended = { state: "fresh" as const, needsUser: 0, withChet: 0, unknown: 0 };
  const stale = { state: "stale" as const, pending: 0, tasks: tasks(1, "stale") };
  expect(pendingIndicator(stale)).toMatchObject({ text: "~1", state: "stale", count: 1 });
  expect(pendingIndicator({ ...stale, unattended })).toMatchObject({ text: "~1", state: "stale" });
  // The total never adds a stale count, of requests or of tasks.
  expect(aggregatePendingIndicator({ g: { state: "stale", pending: 3 } }, ["g"])?.text).toBe("?");
  expect(aggregatePendingIndicator({ g: stale }, ["g"])?.text).toBe("?");
  expect(aggregatePendingIndicator({ g: { ...stale, unattended } }, ["g"])?.text).toBe("?");
});

it("totals tasks across Groups, and keeps a Group whose tasks cannot be read visible", () => {
  const summaries = {
    a: { state: "fresh" as const, pending: 2, tasks: tasks(1) },
    b: { state: "fresh" as const, pending: 0, tasks: tasks(2) },
    c: { state: "fresh" as const, pending: 0, tasks: tasksUnknown },
    d: { state: "unknown" as const, pending: null, tasks: tasks(1) },
  };
  expect(aggregatePendingIndicator(summaries, ["a", "b"])?.text).toBe("5");
  expect(aggregatePendingIndicator(summaries, ["a", "c"])?.text).toBe("3+?");
  expect(aggregatePendingIndicator(summaries, ["c"])?.text).toBe("?");
  expect(aggregatePendingIndicator(summaries, ["b", "d"])?.text).toBe("3+?");
});
