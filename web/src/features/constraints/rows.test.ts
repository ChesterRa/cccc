import { expect, it } from "vite-plus/test";

import type { ConstraintEntry } from "./entries";
import { constraintRows } from "./rows";
import { withWithdrawn, type RemovedConstraint } from "./useConstraintStore";

/** Withdraws the named ones in turn, the way the page does, and says what it shows then. */
function shown(texts: string[], withdrawn: string[]) {
  const inForce = (left: string[]) =>
    left.map(
      (text, index): ConstraintEntry => ({ id: text, text, index, date: "", sourceEventId: "" }),
    );
  let left = texts;
  let removed: RemovedConstraint[] = [];
  for (const text of withdrawn) {
    removed = withWithdrawn(removed, inForce(left)[left.indexOf(text)]);
    left = left.filter((item) => item !== text);
  }
  return constraintRows(inForce(left), removed).map((row) =>
    row.removed ? `(${row.entry.text})` : row.entry.text,
  );
}

it("keeps every withdrawn constraint in its place, whatever order they went in", () => {
  const all = ["a", "b", "c", "d"];
  expect(shown(all, ["b"])).toEqual(["a", "(b)", "c", "d"]);
  expect(shown(all, ["b", "a"])).toEqual(["(a)", "(b)", "c", "d"]);
  expect(shown(all, ["a", "b"])).toEqual(["(a)", "(b)", "c", "d"]);
  expect(shown(all, ["b", "c"])).toEqual(["a", "(b)", "(c)", "d"]);
  expect(shown(all, ["d", "b", "a"])).toEqual(["(a)", "(b)", "c", "(d)"]);
  expect(shown(all, ["c", "a", "d", "b"])).toEqual(["(a)", "(b)", "(c)", "(d)"]);
});
