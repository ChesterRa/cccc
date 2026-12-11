import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import {
  fetchActiveCodexVoiceCall,
  type CodexVoiceAnalystInfo,
} from "../../services/api/codexVoice";

const POLL_INTERVAL_MS = 1200;

/**
 * Keeps a managed Analyst's snapshot current while `active`. Call events carry
 * phase and output, but not permissions or the full queue. A read that started
 * before the latest control command (`revision`) is discarded. `staleGeneration`
 * names the generation whose snapshot two consecutive reads failed to refresh;
 * `markFresh` clears it when a control response brought a current snapshot.
 */
export function useAnalystSnapshotPolling({
  generation,
  active,
  onSnapshot,
  revision,
}: {
  generation: string;
  active: boolean;
  /** Keep this stable: a new function restarts the polling. */
  onSnapshot: (analyst: CodexVoiceAnalystInfo) => void;
  revision?: RefObject<number>;
}): { staleGeneration: string | null; markFresh: () => void } {
  const [staleGeneration, setStaleGeneration] = useState<string | null>(null);
  const ownRevision = useRef(0);
  const controlRevision = revision ?? ownRevision;
  useEffect(() => {
    if (!active) return;
    let alive = true;
    let failedReads = 0;
    let failureRevision = controlRevision.current;
    setStaleGeneration(null);
    let timer: ReturnType<typeof setTimeout>;
    const recordFailure = (readRevision: number) => {
      if (!alive || readRevision !== controlRevision.current) return;
      if (readRevision !== failureRevision) {
        failureRevision = readRevision;
        failedReads = 0;
      }
      failedReads += 1;
      if (failedReads >= 2) setStaleGeneration(generation);
    };
    const poll = async () => {
      const readRevision = controlRevision.current;
      try {
        const response = await fetchActiveCodexVoiceCall();
        if (
          alive &&
          readRevision === controlRevision.current &&
          response.ok &&
          response.result.analyst?.generation === generation
        ) {
          failureRevision = readRevision;
          failedReads = 0;
          setStaleGeneration(null);
          onSnapshot(response.result.analyst);
        } else if (!response.ok) recordFailure(readRevision);
      } catch {
        // Keep the last snapshot and distinguish persistent read failure from
        // one transient event. Never replay inputs or restart the Analyst.
        recordFailure(readRevision);
      }
      if (alive) timer = setTimeout(() => void poll(), POLL_INTERVAL_MS);
    };
    void poll();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [active, generation, onSnapshot, controlRevision]);
  const markFresh = useCallback(() => setStaleGeneration(null), []);
  return { staleGeneration, markFresh };
}
