import type { GroupContext } from "../../types";

/** One constraint the Group follows now, with what CCCC knows about where it came from. */
export interface ConstraintEntry {
  /** Empty when the list came without details, as from an older CCCC: then it is only text. */
  id: string;
  text: string;
  /** Its place in the list. */
  index: number;
  /** When the user said it, or when it was recorded; empty when unknown. */
  date: string;
  /** The user's message it came from, only where this page may show that message. */
  sourceEventId: string;
  /** The day of the entry it took the place of: empty when that day is unknown. */
  replacesDate?: string;
}

interface ConstraintView {
  entries: ConstraintEntry[];
  bySource: Map<string, ConstraintEntry[]>;
}

type Coordination = NonNullable<GroupContext["coordination"]>;

const NONE: ConstraintEntry[] = [];
// Message rows read this on every store change, so one snapshot is worked out once and hands
// out the same arrays each time.
const views = new WeakMap<Coordination, ConstraintView>();

function viewOf(context: GroupContext | null | undefined): ConstraintView | null {
  const coordination = context?.coordination;
  if (!coordination) return null;
  const known = views.get(coordination);
  if (known) return known;

  const texts = coordination.brief?.constraints ?? [];
  // Details describe the list by position, so they count only when both have the same length.
  const meta =
    coordination.constraint_meta?.length === texts.length ? coordination.constraint_meta : [];
  const sources = coordination.constraint_sources ?? {};
  const entries = texts.flatMap((text, index): ConstraintEntry[] => {
    if (!text.trim()) return [];
    const details = meta[index];
    return [
      {
        id: details?.id ?? "",
        text,
        index,
        date: details?.source_at ?? details?.recorded_at ?? "",
        sourceEventId: details ? (sources[details.id] ?? "") : "",
        ...(details?.replaces ? { replacesDate: details.replaces.date ?? "" } : {}),
      },
    ];
  });
  const bySource = new Map<string, ConstraintEntry[]>();
  for (const entry of entries) {
    if (!entry.sourceEventId) continue;
    const same = bySource.get(entry.sourceEventId);
    if (same) same.push(entry);
    else bySource.set(entry.sourceEventId, [entry]);
  }
  const view = { entries, bySource };
  views.set(coordination, view);
  return view;
}

/** Every constraint in force, in order. */
export function constraintEntries(context: GroupContext | null | undefined): ConstraintEntry[] {
  return viewOf(context)?.entries ?? NONE;
}

/** The constraints in force that were recorded from one of the user's messages. */
export function constraintsFromMessage(
  context: GroupContext | null | undefined,
  eventId: string,
): ConstraintEntry[] {
  return (eventId && viewOf(context)?.bySource.get(eventId)) || NONE;
}
