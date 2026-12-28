import { expect, it } from "vite-plus/test";

import { normalizeContext } from "../../services/api";
import { constraintEntries, constraintsFromMessage } from "./entries";

const context = (coordination: Record<string, unknown>) => normalizeContext({ coordination });

it("joins each constraint with its own day, message and predecessor", () => {
  const value = context({
    brief: { constraints: ["English and Japanese notes", "Ask before paying", "No force push"] },
    constraints_rev: 7,
    constraint_meta: [
      {
        id: "c3",
        recorded_by: "lead",
        recorded_at: "2027-01-20T06:31:00Z",
        source_at: "2027-01-20T06:30:00Z",
        replaces: { id: "c1", date: "2026-12-28T02:20:43Z" },
      },
      { id: "c2", recorded_by: "user", recorded_at: "2026-12-20T01:00:00Z" },
      { id: "c0", replaces: { id: "b9" } },
    ],
    constraint_sources: { c3: "ev-jan" },
  });
  expect(value.coordination?.constraints_rev).toBe(7);
  expect(constraintEntries(value)).toEqual([
    {
      id: "c3",
      text: "English and Japanese notes",
      index: 0,
      date: "2027-01-20T06:30:00Z",
      sourceEventId: "ev-jan",
      replacesDate: "2026-12-28T02:20:43Z",
    },
    {
      id: "c2",
      text: "Ask before paying",
      index: 1,
      date: "2026-12-20T01:00:00Z",
      sourceEventId: "",
    },
    { id: "c0", text: "No force push", index: 2, date: "", sourceEventId: "", replacesDate: "" },
  ]);
});

it("finds every constraint one message settled, and the same list each time", () => {
  const value = context({
    brief: { constraints: ["A", "B", "C"] },
    constraint_meta: [{ id: "1" }, { id: "2" }, { id: "3" }],
    constraint_sources: { "1": "ev", "3": "ev", "2": "other" },
  });
  const found = constraintsFromMessage(value, "ev");
  expect(found.map((entry) => entry.text)).toEqual(["A", "C"]);
  // A message row reads this on every store change; a new array each time would redraw it.
  expect(constraintsFromMessage(value, "ev")).toBe(found);
  expect(constraintsFromMessage(value, "none")).toBe(constraintsFromMessage(value, "nobody"));
  expect(constraintsFromMessage(null, "ev")).toEqual([]);
});

it.each([
  ["an older CCCC sends none", undefined],
  ["they describe another list", [{ id: "1" }]],
  ["one of them cannot be read", [{ id: "1" }, { recorded_at: "2026-12-20T01:00:00Z" }]],
])("keeps the words alone when the details are missing: %s", (_, meta) => {
  const value = context({
    brief: { constraints: ["A", "B"] },
    constraint_meta: meta,
    constraint_sources: { "1": "ev" },
  });
  expect(constraintEntries(value)).toEqual([
    { id: "", text: "A", index: 0, date: "", sourceEventId: "" },
    { id: "", text: "B", index: 1, date: "", sourceEventId: "" },
  ]);
  expect(constraintsFromMessage(value, "ev")).toEqual([]);
});
