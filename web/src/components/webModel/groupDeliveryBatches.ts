import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { fetchWebModelBrowserSurfaceSession } from "../../services/api";
import { useUIStore } from "../../stores/useUIStore";
import { isBrowserWebModelRuntime, type Actor } from "../../types";
import { actorGenerationIdentity } from "../../utils/actorIdentity";

type Batch = { deliveryId: string; eventIds: ReadonlySet<string> };

async function currentBatch(groupId: string, actorId: string): Promise<Batch | null> {
  const response = await fetchWebModelBrowserSurfaceSession(groupId, actorId, { inspect: false });
  if (!response.ok) return null;
  const session = response.result.browser_session;
  // The same batch can become resumable after turn completion without a new
  // alert. Let the dialog recheck that permission. An unbound target can
  // retain old IDs, but no longer identifies a conversation to inspect.
  if (
    session.last_delivery_status !== "ambiguous" ||
    session.delivery_target?.kind !== "existing_chat" ||
    !session.last_delivery_id?.trim() ||
    !Array.isArray(session.last_event_ids) ||
    !session.last_event_ids.length
  ) {
    return null;
  }
  return { deliveryId: session.last_delivery_id, eventIds: new Set(session.last_event_ids) };
}

// A member can have many historical receipts, but only one current browser target.
// Share a lazy read across row mounts for the duration of the member's alert.
export function useGroupDeliveryBatches(
  groupId: string,
  actors: readonly Actor[],
  readOnly?: boolean,
) {
  const admin = useUIStore((state) => state.isWebAdmin === true && !state.webReadOnly);
  const requests = useRef(new Map<string, Promise<Batch | null>>());
  const [batches, setBatches] = useState(new Map<string, Batch>());
  const keys = useMemo(() => {
    const result = new Map<string, string>();
    if (!groupId || !admin || readOnly) return result;
    for (const actor of actors) {
      if (
        !isBrowserWebModelRuntime(actor.runtime) ||
        actor.web_model_delivery_attention !== "ambiguous"
      )
        continue;
      const generation = actorGenerationIdentity(actor);
      if (generation) result.set(actor.id, JSON.stringify([groupId, actor.id, generation]));
    }
    return result;
  }, [groupId, actors, admin, readOnly]);

  useEffect(() => {
    if (!requests.current.size) return;
    const active = new Set(keys.values());
    const before = requests.current.size;
    for (const key of requests.current.keys()) {
      if (!active.has(key)) requests.current.delete(key);
    }
    if (requests.current.size === before) return;
    setBatches((prev) => {
      if ([...prev.keys()].every((key) => active.has(key))) return prev;
      return new Map([...prev].filter(([key]) => active.has(key)));
    });
  }, [keys]);

  const load = useCallback(
    (actorId: string, key: string) => {
      if (requests.current.has(key)) return;
      const request = currentBatch(groupId, actorId).catch(() => null);
      requests.current.set(key, request);
      void request.then((batch) => {
        if (batch && requests.current.get(key) === request) {
          setBatches((prev) => new Map(prev).set(key, batch));
        }
      });
    },
    [groupId],
  );
  const dismiss = useCallback((key: string, id: string) => {
    setBatches((prev) => {
      if (prev.get(key)?.deliveryId !== id) return prev;
      const next = new Map(prev);
      next.delete(key);
      return next;
    });
  }, []);
  return { groupId, keys, batches, load, dismiss };
}

export const GroupDeliveryContext = createContext<ReturnType<
  typeof useGroupDeliveryBatches
> | null>(null);

export function useGroupDeliveryBatch(
  groupId: string | undefined,
  actorId: string,
  eventId?: string,
) {
  const context = useContext(GroupDeliveryContext);
  const key =
    groupId && context?.groupId === groupId && eventId ? context.keys.get(actorId) : undefined;
  const load = context?.load;
  useEffect(() => {
    if (key) load?.(actorId, key);
  }, [key, actorId, load]);
  if (!key || !eventId || !context) return null;
  const batch = context.batches.get(key);
  if (!batch?.eventIds.has(eventId)) return null;
  return { deliveryId: batch.deliveryId, dismiss: () => context.dismiss(key, batch.deliveryId) };
}
