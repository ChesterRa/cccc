import type { ConstraintEntry } from "./entries";
import type { RemovedConstraint } from "./useConstraintStore";

export type ConstraintRow = { key: string } & (
  | { entry: ConstraintEntry; removed: false }
  | { entry: RemovedConstraint; removed: true }
);

/**
 * The constraints in force with the ones just withdrawn still in the place they had. Rows are
 * keyed by their words, not their ID: an undo records the same words again under a new ID.
 */
export function constraintRows(
  entries: ConstraintEntry[],
  removed: RemovedConstraint[],
): ConstraintRow[] {
  const gone = new Set(removed.map((entry) => entry.id));
  const seen = new Map<string, number>();
  const keyOf = ({ text }: ConstraintEntry) => {
    const count = (seen.get(text) ?? 0) + 1;
    seen.set(text, count);
    return `${count}:${text}`;
  };
  return [
    ...removed.map((entry): ConstraintRow => ({ key: keyOf(entry), entry, removed: true })),
    ...entries
      .filter((entry) => !gone.has(entry.id))
      .map((entry): ConstraintRow => ({ key: keyOf(entry), entry, removed: false })),
  ].sort((a, b) => a.entry.index - b.entry.index);
}
