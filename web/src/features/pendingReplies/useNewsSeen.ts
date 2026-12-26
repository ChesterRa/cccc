import { useContext, useEffect, useRef } from "react";
import { useGroupStore } from "../../stores/useGroupStore";
import { groupMessagesVisible, useUIStore } from "../../stores/useUIStore";
import { PendingSummaryContext } from "./context";

const CHECK_MS = 500;
const SCROLL_STEP_MS = 100;
const ACTIONS = ["pointerdown", "keydown", "wheel", "touchmove"] as const;

type Due = { events: readonly { id?: string }[]; newest: string };
const NOTHING: Due = { events: [], newest: "" };

/** Part of the message is on screen with nothing over it. */
function shown(row: Element): boolean {
  const box = row.getBoundingClientRect();
  const top = Math.max(box.top, 0);
  const height = Math.min(box.bottom, window.innerHeight) - top;
  if (height <= 0) return false;
  const x = box.left + box.width / 2;
  return [0.25, 0.5, 0.75].some((part) =>
    row.contains(document.elementFromPoint(x, top + height * part)),
  );
}

/**
 * Remembers which messages the person has had in front of them, which puts the Group's dot out. A
 * message counts once they have done something here after it came and it is on screen. Opening the
 * Group and coming back to the page count for what was already new by then. A page left open
 * overnight scrolls to new messages, and opens another Group when its own is gone, by itself.
 */
export function useNewsSeen(groupId: string): void {
  const context = useContext(PendingSummaryContext);
  const summaries = context?.summaries;
  const attended = context?.attended;
  const latest = useRef(context);
  latest.current = context;
  const visible = useUIStore((state) => groupMessagesVisible(groupId, state));
  const openedByPage = useGroupStore((state) => state.openedByPage);
  /** The summary known when the person came, until the next one is read. */
  const came = useRef<unknown>(null);
  /** The messages that had come by the last action, and the newest one known to be new. */
  const due = useRef<Due>(NOTHING);

  // The first summary read after the person came says what was waiting for them.
  useEffect(() => {
    const newest = summaries?.[groupId]?.newMessageId;
    if (!came.current || came.current === summaries || newest === undefined) return;
    came.current = null;
    if (newest) due.current = { ...due.current, newest };
  }, [groupId, summaries]);

  useEffect(() => {
    came.current = null;
    due.current = NOTHING;
    if (!visible || !attended) return;
    const newest = () => latest.current?.summaries[groupId]?.newMessageId || "";
    const look = () => {
      if (document.visibilityState !== "visible" || !document.hasFocus()) return;
      const lit = !attended.has(newest());
      for (const row of document.querySelectorAll('[data-message-row="true"]')) {
        const id = row.getAttribute("data-message-id");
        if (!id || attended.has(id)) continue;
        const { events, newest: known } = due.current;
        if ((id === known || events.some((event) => event.id === id)) && shown(row))
          attended.add(id);
      }
      if (lit && attended.has(newest())) latest.current?.refresh();
    };
    let looked = -Infinity;
    const act = () => {
      const events = useGroupStore.getState().chatByGroup[groupId]?.events ?? [];
      due.current = { events, newest: newest() };
      // At once, before a click leads elsewhere, but not for every step of a scroll.
      if (performance.now() - looked < SCROLL_STEP_MS) return;
      looked = performance.now();
      look();
    };
    const come = () => {
      came.current = latest.current?.summaries;
      latest.current?.refresh();
    };
    const back = () => {
      if (document.visibilityState === "visible") come();
    };
    if (!openedByPage) come();
    const timer = window.setInterval(look, CHECK_MS);
    for (const name of ACTIONS)
      window.addEventListener(name, act, { capture: true, passive: true });
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      for (const name of ACTIONS) window.removeEventListener(name, act, { capture: true });
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
      window.clearInterval(timer);
    };
  }, [attended, groupId, openedByPage, visible]);
}
