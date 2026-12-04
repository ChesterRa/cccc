import { openEventStream, type EventStreamSource } from "../services/realtime/eventStream";
// Global metadata subscription on the shared realtime connection.
// Falls back to polling after consecutive connection errors.

import { useEffect, useRef } from "react";
import * as api from "../services/api";
import { publishCapabilityChanged } from "../utils/capabilityEvents";
import {
  handlePageSoundAuthRequired,
  handlePageSoundEvent,
  handlePageSoundStreamOpen,
  pageSoundRuntime,
  subscribePageSoundRuntime,
} from "../features/pageSound/controller";
import { refreshGlobalEventsFallback } from "./globalEventFallback";
import {
  globalEventErrorCode,
  shouldKeepGlobalEventsConnected,
  shouldRefreshActorsAfterGlobalEvent,
  shouldRefreshCapabilitiesAfterGlobalEvent,
  shouldRefreshCapabilitiesAfterGlobalEventsOpen,
  shouldRefreshGroupsAfterGlobalEvent,
  shouldRefreshGroupsAfterGlobalEventsOpen,
} from "./globalEventRefreshPolicy";

export * from "./globalEventRefreshPolicy";

interface UseGlobalEventsOptions {
  /** Callback to refresh groups when events are received */
  refreshGroups: () => void;
  /** Callback to refresh actors for the selected group when lifecycle changes land */
  refreshActors?: (groupId: string, opts?: { includeUnread?: boolean }) => Promise<void> | void;
  /** Currently selected group id */
  selectedGroupId?: string;
  /** Callback when effective capability state for the selected group changed */
  refreshCapabilities?: (groupId: string) => void;
}

/**
 * Subscribes to the global events stream to keep sidebar status in sync.
 * Falls back to polling after 3 consecutive SSE errors.
 * The page that plays the page sounds stays subscribed while hidden; it only plays sounds
 * then, and catches up the sidebar when shown again.
 */
export function useGlobalEvents({
  refreshGroups,
  refreshActors,
  selectedGroupId,
  refreshCapabilities,
}: UseGlobalEventsOptions): void {
  // Use ref to avoid recreating realtime subscription when refreshGroups reference changes
  const refreshGroupsRef = useRef(refreshGroups);
  const refreshActorsRef = useRef(refreshActors);
  const refreshCapabilitiesRef = useRef(refreshCapabilities);
  const selectedGroupIdRef = useRef(selectedGroupId);
  const hasConnectedOnceRef = useRef(false);
  useEffect(() => {
    refreshGroupsRef.current = refreshGroups;
  }, [refreshGroups]);
  useEffect(() => {
    refreshActorsRef.current = refreshActors;
  }, [refreshActors]);
  useEffect(() => {
    refreshCapabilitiesRef.current = refreshCapabilities;
  }, [refreshCapabilities]);
  useEffect(() => {
    selectedGroupIdRef.current = selectedGroupId;
  }, [selectedGroupId]);

  useEffect(() => {
    let es: EventStreamSource | null = null;
    let fallbackTimer: number | null = null;
    let fallbackDelayMs = 10000;
    let errorCount = 0;
    let playsSound = pageSoundRuntime().leader;
    // Set while the stream stays open on a hidden page, which skips the sidebar refreshes.
    let missedWhileHidden = false;

    function clearFallbackTimer() {
      if (fallbackTimer) {
        window.clearTimeout(fallbackTimer);
        fallbackTimer = null;
      }
    }

    function closeRealtime() {
      if (es) {
        es.close();
        es = null;
      }
    }

    function invalidateAndRefreshGroups() {
      api.invalidateGroupsRead();
      refreshGroupsRef.current();
    }

    function refreshSelectedActors() {
      const gid = String(selectedGroupIdRef.current || "").trim();
      if (!gid || !refreshActorsRef.current) return;
      api.clearActorsReadOnlyRequest(gid);
      void refreshActorsRef.current(gid, { includeUnread: false });
    }

    function refreshSelectedCapabilities() {
      const gid = String(selectedGroupIdRef.current || "").trim();
      if (!gid) return;
      if (refreshCapabilitiesRef.current) {
        refreshCapabilitiesRef.current(gid);
        return;
      }
      publishCapabilityChanged(gid);
    }

    function refreshAfterOpen() {
      const shouldRefresh = shouldRefreshGroupsAfterGlobalEventsOpen(hasConnectedOnceRef.current);
      const shouldRefreshCapabilities = shouldRefreshCapabilitiesAfterGlobalEventsOpen(
        hasConnectedOnceRef.current,
      );
      hasConnectedOnceRef.current = true;
      // Global event streams start from EOF, so both first connect and
      // reconnect need a catch-up refresh to cover the open window.
      if (shouldRefresh) {
        invalidateAndRefreshGroups();
        refreshSelectedActors();
      }
      if (shouldRefreshCapabilities) {
        refreshSelectedCapabilities();
      }
    }

    function scheduleFallbackPoll() {
      if (fallbackTimer) return;
      fallbackTimer = window.setTimeout(() => {
        fallbackTimer = null;
        refreshGlobalEventsFallback(document.hidden, invalidateAndRefreshGroups);
        if (!document.hidden) {
          // While in polling fallback, periodically attempt to restore the subscription.
          // If reconnect succeeds, onopen() clears fallback polling.
          if (!es) {
            connectRealtime();
          }
        }
        fallbackDelayMs = Math.min(fallbackDelayMs * 2, 60000);
        scheduleFallbackPoll();
      }, fallbackDelayMs);
    }

    function connectRealtime() {
      if (!shouldKeepGlobalEventsConnected(document.hidden, playsSound)) {
        closeRealtime();
        clearFallbackTimer();
        return;
      }
      if (es) return;
      es = openEventStream(api.withAuthToken("/api/v1/events/stream"));
      es.addEventListener("event", (e) => {
        try {
          const ev = JSON.parse((e as MessageEvent).data || "{}");
          handlePageSoundEvent(ev);
          if (document.hidden) {
            missedWhileHidden = true;
            return;
          }
          if (shouldRefreshGroupsAfterGlobalEvent(ev)) {
            invalidateAndRefreshGroups();
          }
          if (shouldRefreshActorsAfterGlobalEvent(ev, selectedGroupIdRef.current || "")) {
            refreshSelectedActors();
          }
          if (shouldRefreshCapabilitiesAfterGlobalEvent(ev, selectedGroupIdRef.current || "")) {
            refreshSelectedCapabilities();
          }
        } catch {
          /* ignore parse errors */
        }
      });
      es.onopen = () => {
        errorCount = 0; // Reset on successful connection
        fallbackDelayMs = 10000;
        clearFallbackTimer();
        handlePageSoundStreamOpen();
        if (document.hidden) {
          missedWhileHidden = true;
          return;
        }
        refreshAfterOpen();
      };
      es.onerror = (event) => {
        if (globalEventErrorCode(event) === "auth_required") handlePageSoundAuthRequired();
        // Hidden, only the page that plays sounds is connected: the transport keeps retrying
        // it, without polling. Giving up the sounds above may also have closed the stream.
        if (!es || document.hidden) return;
        errorCount++;
        // After 3 consecutive errors, fallback to polling
        if (errorCount >= 3 && !fallbackTimer) {
          es?.close();
          es = null;
          scheduleFallbackPoll();
        }
      };
    }

    function handleVisibilityChange() {
      if (!shouldKeepGlobalEventsConnected(document.hidden, playsSound)) {
        closeRealtime();
        clearFallbackTimer();
        return;
      }
      errorCount = 0;
      fallbackDelayMs = 10000;
      if (document.hidden) {
        // The page that plays sounds stays connected while hidden, without polling.
        clearFallbackTimer();
        missedWhileHidden = true;
        connectRealtime();
        return;
      }
      // A stream still open from the hidden time does not open again, so catch up here;
      // one that is reconnecting catches up when it opens.
      const catchUp = es?.readyState === 1 && missedWhileHidden;
      missedWhileHidden = false;
      connectRealtime();
      if (catchUp) refreshAfterOpen();
    }

    function handlePageSoundChange() {
      const next = pageSoundRuntime().leader;
      if (next === playsSound) return;
      playsSound = next;
      // A visible page is connected either way; a hidden one connects only to play sounds.
      if (document.hidden) handleVisibilityChange();
    }

    connectRealtime();
    document.addEventListener("visibilitychange", handleVisibilityChange);
    const unsubscribePageSound = subscribePageSoundRuntime(handlePageSoundChange);

    return () => {
      unsubscribePageSound();
      document.removeEventListener("visibilitychange", handleVisibilityChange);
      closeRealtime();
      clearFallbackTimer();
      hasConnectedOnceRef.current = false;
    };
  }, []); // Empty deps - only run on mount/unmount
}
