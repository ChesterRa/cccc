import { expect, it } from "vite-plus/test";
import { aggregatePendingIndicator, pendingIndicator } from "./indicator";
import {
  nowSummary,
  parseSnoozes,
  snoozedRequestKey,
  snoozedRows,
  snoozeDurationLabel,
  snoozeTimeText,
  snoozeWritable,
} from "./snooze";
import type { Summary, UserTaskItem } from "./usePendingSummary";
import type { GroupMeta } from "../../types";

const task = (taskId: string): UserTaskItem => ({
  taskId,
  title: `Task ${taskId}`,
  assignee: "worker",
  assigneeName: "Worker",
  rev: 3,
  instructions: [`m-${taskId}`],
  replyTarget: null,
});
const asked = (id: string, until: string, extra: Record<string, unknown> = {}) => ({
  kind: "request",
  id,
  by: "peer",
  ts: "2027-01-02T01:00:00Z",
  preview: `Question ${id}`,
  until,
  ...extra,
});

it("reads what the daemon put off and refuses anything it cannot vouch for", () => {
  // An older daemon does not snooze: no tabs, no clock.
  expect(parseSnoozes(undefined)).toBeUndefined();
  const parsed = parseSnoozes({
    state: "fresh",
    pending: 1,
    task_count: 0,
    items: [
      asked("r1", "2027-01-02T08:00:00Z", { by_title: " Codex ", preview: "  " }),
      { kind: "task", id: "T1", until: "2027-01-03T08:00:00Z" },
    ],
  });
  expect(parsed).toEqual({
    state: "fresh",
    pending: 1,
    taskCount: 0,
    items: [
      {
        kind: "request",
        id: "r1",
        by: "peer",
        byName: "Codex",
        ts: "2027-01-02T01:00:00Z",
        preview: null,
        until: "2027-01-02T08:00:00Z",
      },
      { kind: "task", id: "T1", until: "2027-01-03T08:00:00Z" },
    ],
  });
  for (const broken of [
    null,
    { state: "unknown" },
    { state: "fresh", pending: -1, task_count: 0, items: [] },
    { state: "fresh", pending: 0, task_count: 0, items: [{ kind: "task", id: "T1" }] },
    {
      state: "fresh",
      pending: 0,
      task_count: 0,
      items: [asked("r1", "2027-01-02T08:00:00Z"), asked("r1", "2027-01-02T09:00:00Z")],
    },
  ])
    expect(parseSnoozes(broken)).toEqual({ state: "unknown" });
});

it("counts in Now only what was not put off, and leaves everything in when it cannot tell", () => {
  const summary: Summary = {
    state: "fresh",
    pending: 3,
    revision: "v1",
    unattended: { state: "fresh", needsUser: 3, withChet: 0, unknown: 0 },
    tasks: { state: "fresh", count: 2, items: [task("T1"), task("T2")] },
    snooze: {
      state: "fresh",
      pending: 1,
      taskCount: 1,
      unattended: { state: "fresh", needsUser: 1, withChet: 0, unknown: 0 },
      items: [
        {
          kind: "request",
          id: "r2",
          by: "peer",
          byName: "peer",
          ts: "2027-01-02T01:00:00Z",
          preview: "Q",
          until: "2027-01-02T08:00:00Z",
        },
        {
          kind: "request",
          id: "r1",
          by: "peer",
          byName: "peer",
          ts: "2027-01-02T01:00:00Z",
          preview: "Q",
          until: "2027-01-02T08:00:00Z",
        },
        { kind: "task", id: "T2", until: "2027-01-02T08:00:00Z" },
      ],
    },
  };
  const now = nowSummary(summary)!;
  expect(now.pending).toBe(1);
  expect(now.unattended).toEqual({ state: "fresh", needsUser: 1, withChet: 0, unknown: 0 });
  expect(now.tasks).toEqual({ state: "fresh", count: 1, items: [task("T1")] });
  expect("snooze" in now).toBe(false);
  // Applying it twice changes nothing: every count reads the same Now.
  expect(nowSummary(now)).toEqual(now);
  expect(pendingIndicator(summary)).toEqual(pendingIndicator(now));
  expect(aggregatePendingIndicator({ g: summary }, ["g"])).toEqual(
    aggregatePendingIndicator({ g: now }, ["g"]),
  );
  expect(snoozedRequestKey(summary)).toBe('["r1","r2"]');
  expect(snoozeWritable(summary)).toBe(true);
  // The raw summary keeps every open item for the drafts and dots that read it.
  expect(summary.pending).toBe(3);

  const unknown: Summary = { ...summary, snooze: { state: "unknown" } };
  const shown = nowSummary(unknown)!;
  expect(shown.pending).toBe(3);
  expect(shown.tasks).toEqual(summary.tasks);
  expect(snoozedRequestKey(unknown)).toBe("");
  expect(snoozeWritable(unknown)).toBe(false);
  // A task count the daemon could not give leaves the tasks unknown, not empty.
  const noTaskCount: Summary = {
    ...summary,
    snooze: { ...(summary.snooze as { state: "fresh" } & typeof summary.snooze), taskCount: null },
  } as Summary;
  expect(nowSummary(noTaskCount)!.tasks).toEqual({ state: "unknown", count: null, items: null });
  expect(
    snoozeWritable({ ...summary, snooze: { ...summary.snooze!, state: "stale" } } as Summary),
  ).toBe(false);
});

const t = (key: string, options: Record<string, unknown> = {}) =>
  `${key}(${Object.entries(options)
    .map(([name, value]) => `${name}=${value}`)
    .join(",")})`;

it("says when it comes back by day name and time, in the reader's language", () => {
  const now = new Date(2027, 0, 4, 9, 30); // Monday
  const at = (days: number, hour: number) => new Date(2027, 0, 4 + days, hour, 5);
  expect(snoozeTimeText(at(0, 12), now, "en", t)).toBe("snoozeToday(time=12:05)");
  expect(snoozeTimeText(at(1, 0), now, "en", t)).toBe("snoozeTomorrow(time=00:05)");
  expect(snoozeTimeText(at(3, 21), now, "en", t)).toBe("snoozeWeekday(day=Thu,time=21:05)");
  expect(snoozeTimeText(at(3, 21), now, "zh", t)).toBe("snoozeWeekday(day=周四,time=21:05)");
  expect(snoozeTimeText(at(3, 21), now, "ja", t)).toBe("snoozeWeekday(day=木,time=21:05)");
  expect(snoozeTimeText(at(7, 9), now, "en", t)).toBe("snoozeDate(date=Jan 11,time=09:05)");
  expect(snoozeTimeText(at(7, 9), now, "zh", t)).toBe("snoozeDate(date=1月11日,time=09:05)");
  expect(snoozeDurationLabel(10800, t)).toBe("snoozeHours(count=3)");
  expect(snoozeDurationLabel(172800, t)).toBe("snoozeDays(count=2)");
  expect(snoozeDurationLabel(604800, t)).toBe("snoozeWeek()");
});

it("lists snoozed items soonest back first and skips a task the summary no longer lists", () => {
  const groups = [
    { group_id: "g_b", title: "Beta" },
    { group_id: "g_a", title: "" },
    { group_id: "g_c", title: "Gamma" },
  ] as GroupMeta[];
  const snooze = (items: unknown[]) =>
    parseSnoozes({ state: "fresh", pending: 0, task_count: 0, items });
  const summaries: Record<string, Summary> = {
    g_b: {
      state: "fresh",
      pending: 1,
      tasks: { state: "fresh", count: 1, items: [task("T9")] },
      snooze: snooze([
        asked("rb", "2027-01-02T10:00:00Z"),
        { kind: "task", id: "T9", until: "2027-01-02T08:00:00Z" },
        { kind: "task", id: "gone", until: "2027-01-02T07:00:00Z" },
      ]),
    },
    g_a: { state: "fresh", pending: 1, snooze: snooze([asked("ra", "2027-01-02T10:00:00Z")]) },
    g_c: { state: "fresh", pending: 1, snooze: { state: "unknown" } },
  };
  const rows = snoozedRows(groups, summaries);
  expect(rows.map((row) => [row.groupId, row.item.id])).toEqual([
    ["g_b", "T9"],
    ["g_a", "ra"],
    ["g_b", "rb"],
  ]);
  expect(rows[0].task?.rev).toBe(3);
  expect(rows[1].groupTitle).toBe("g_a");
});
