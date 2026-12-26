import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  fetchPendingReplySummary,
  markMessageSeen,
  type PendingReplySummary,
} from "../../services/api/pendingReplies";

export type UnattendedBreakdown =
  | { state: "fresh"; needsUser: number; withChet: number; unknown: number }
  | { state: "unknown"; needsUser: null; withChet: null; unknown: null };

export type Summary = {
  state: "fresh" | "stale" | "unknown";
  pending: number | null;
  unattended?: UnattendedBreakdown;
  revision?: string;
  newMessageId?: string | null;
  oldestTs?: string | null;
  asOf?: string;
  accessDenied?: boolean;
  /** The running daemon has no such operation, as one from another build may not. */
  daemonUnsupported?: boolean;
  /** No read has finished yet: the state is not known to be unavailable. */
  unread?: boolean;
};

const UNKNOWN: Summary = { state: "unknown", pending: null };
// Every finished read replaces it, by a summary or by one of the UNKNOWN forms above.
const UNREAD: Summary = { ...UNKNOWN, unread: true };
const UNATTENDED_UNKNOWN: UnattendedBreakdown = {
  state: "unknown",
  needsUser: null,
  withChet: null,
  unknown: null,
};
const INTERVAL_MS = 5000;

function nonNegativeInt(value: unknown): value is number {
  return Number.isSafeInteger(value) && (value as number) >= 0;
}

function parseUnattended(value: unknown, pending: number): UnattendedBreakdown | undefined {
  if (value === undefined) return undefined;
  if (!value || typeof value !== "object" || Array.isArray(value)) return UNATTENDED_UNKNOWN;
  const record = value as Record<string, unknown>;
  if (
    record.state === "fresh" &&
    nonNegativeInt(record.needs_user) &&
    nonNegativeInt(record.with_chet) &&
    nonNegativeInt(record.unknown) &&
    record.needs_user + record.with_chet + record.unknown === pending
  ) {
    return {
      state: "fresh",
      needsUser: record.needs_user,
      withChet: record.with_chet,
      unknown: record.unknown,
    };
  }
  return UNATTENDED_UNKNOWN;
}

function validSummary(value: PendingReplySummary): Summary {
  if (
    value.state !== "fresh" ||
    !Number.isSafeInteger(value.pending) ||
    (value.pending as number) < 0 ||
    typeof value.revision !== "string" ||
    !value.revision
  )
    return UNKNOWN;
  const unattended = parseUnattended(value.unattended, value.pending as number);
  return {
    state: "fresh",
    pending: value.pending,
    ...(unattended ? { unattended } : {}),
    revision: value.revision,
    ...(value.new_message_id === null || typeof value.new_message_id === "string"
      ? { newMessageId: value.new_message_id || null }
      : {}),
    oldestTs: value.oldest_ts,
    asOf: value.as_of,
  };
}

/** A single user-scoped read supplies all sidebar counts; failures are never zero. */
export function usePendingSummary(enabled: boolean, groupIds: readonly string[]) {
  const key = JSON.stringify([...new Set(groupIds.filter(Boolean))].sort());
  const ids = useMemo<string[]>(() => JSON.parse(key), [key]);
  const [entries, setEntries] = useState<Record<string, Summary>>({});
  // Messages the person has had in front of them on this page, until a summary has answered for
  // them. One that it still calls new is reported and no longer shown as new here.
  const [attended, setAttended] = useState(() => new Set<string>());
  const forgetPerson = useCallback(() => setAttended(new Set()), []);
  const trigger = useRef<() => void>(() => {});
  const refresh = useCallback(() => trigger.current(), []);

  useEffect(() => {
    if (!enabled) {
      setEntries({});
      trigger.current = () => {};
      return;
    }
    let closed = false;
    let pending = false;
    let again = false;
    const controller = new AbortController();
    const allowed = new Set(ids);
    setEntries((current) => Object.fromEntries(ids.map((id) => [id, current[id] ?? UNREAD])));
    const read = async () => {
      if (!enabled || !ids.length || closed) return;
      if (pending) {
        again = true;
        return;
      }
      pending = true;
      const asked = [...attended];
      const response = await fetchPendingReplySummary({ signal: controller.signal }).catch(
        () => null,
      );
      if (!closed) {
        if (response?.ok && response.result && Array.isArray(response.result.groups)) {
          const found = new Map<string, Summary>();
          const duplicates = new Set<string>();
          for (const group of response.result.groups) {
            if (!group || typeof group.group_id !== "string" || !allowed.has(group.group_id))
              continue;
            if (found.has(group.group_id)) duplicates.add(group.group_id);
            else found.set(group.group_id, validSummary(group));
          }
          const told = new Set<string>();
          for (const [groupId, summary] of found) {
            const id = summary.newMessageId;
            if (!id || !attended.has(id)) continue;
            told.add(id);
            found.set(groupId, { ...summary, newMessageId: null });
            // Until it is recorded, the next summary calls it new again and so does this.
            void markMessageSeen(groupId, id).catch(() => null);
          }
          for (const id of asked) if (!told.has(id)) attended.delete(id);
          setEntries(
            Object.fromEntries(
              ids.map((id) => [id, duplicates.has(id) ? UNKNOWN : (found.get(id) ?? UNKNOWN)]),
            ),
          );
        } else {
          const code =
            response && !response.ok ? String(response.error?.code || "").toLowerCase() : "";
          const denied = [
            "auth_required",
            "unauthorized",
            "permission_denied",
            "forbidden",
            "read_only",
          ].includes(code);
          const daemonUnsupported = code === "unknown_op";
          if (denied) attended.clear();
          setEntries((current) =>
            Object.fromEntries(
              ids.map((id) => {
                const previous = current[id];
                return [
                  id,
                  denied
                    ? { ...UNKNOWN, accessDenied: true }
                    : daemonUnsupported
                      ? { ...UNKNOWN, daemonUnsupported: true }
                      : previous?.accessDenied
                        ? previous
                        : previous?.pending != null
                          ? { ...previous, state: "stale" as const }
                          : UNKNOWN,
                ];
              }),
            ),
          );
        }
      }
      pending = false;
      if (again && !closed) {
        again = false;
        void read();
      }
    };
    const visibleRead = () => {
      if (document.visibilityState !== "hidden") void read();
    };
    trigger.current = () => void read();
    visibleRead();
    const timer = window.setInterval(visibleRead, INTERVAL_MS);
    document.addEventListener("visibilitychange", visibleRead);
    return () => {
      closed = true;
      controller.abort();
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", visibleRead);
      trigger.current = () => {};
    };
  }, [attended, enabled, ids]);

  // A scope change is applied immediately, even before the effect runs.
  const summaries = useMemo(
    () => (enabled ? Object.fromEntries(ids.map((id) => [id, entries[id] ?? UNREAD])) : {}),
    [enabled, entries, ids],
  );
  return { summaries, refresh, attended, forgetPerson };
}
