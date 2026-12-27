import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { LedgerEvent } from "../../types";
import type { ChatFollowMode } from "../../stores/useUIStore";
import type { VirtualMessageListProps } from "./types";

export function useReplyTargetNavigation(latestInput: {
  messages: LedgerEvent[];
  shouldVirtualize: boolean;
  onViewContext?: VirtualMessageListProps["onViewContext"];
  missingTargetMessage: string;
  parentRef: React.MutableRefObject<HTMLDivElement | null>;
  onScrollTopChange: (top: number) => void;
  getMessageRowById: (eventId: string) => HTMLDivElement | null;
  scrollToIndexStable: (index: number) => void;
  cancelPendingBottomScroll: () => void;
  setAtBottom: (value: boolean) => void;
  setFollowMode: (value: ChatFollowMode) => void;
}) {
  // Every message row receives openReplyTarget; one identity keeps the rows memoized while a
  // click reads the input of the last committed render.
  const inputRef = useRef(latestInput);
  useLayoutEffect(() => {
    inputRef.current = latestInput;
  });
  const clearHighlightTimerRef = useRef<number | null>(null);
  const clearNoticeTimerRef = useRef<number | null>(null);
  const [highlightEventId, setHighlightEventId] = useState("");
  const [notice, setNotice] = useState("");
  // A loaded quote, Return to latest or leaving this list supersedes a slow read.
  const pendingRead = useRef<(() => void) | undefined>(undefined);
  const cancelReplyRead = useCallback(() => {
    pendingRead.current?.();
    pendingRead.current = undefined;
  }, []);

  const showNotice = useCallback((message: string) => {
    if (clearNoticeTimerRef.current != null) window.clearTimeout(clearNoticeTimerRef.current);
    setNotice(message);
    clearNoticeTimerRef.current = window.setTimeout(() => {
      clearNoticeTimerRef.current = null;
      setNotice("");
    }, 2200);
  }, []);

  const openReplyTarget = useCallback(
    (replyToEventId: string) => {
      const input = inputRef.current;
      const targetId = String(replyToEventId || "").trim();
      if (!targetId) return;
      cancelReplyRead();
      const index = input.messages.findIndex((message) => String(message?.id || "") === targetId);
      if (index < 0) {
        if (input.onViewContext) pendingRead.current = input.onViewContext(targetId);
        else showNotice(input.missingTargetMessage);
        return;
      }

      input.setAtBottom(false);
      input.setFollowMode("detached");
      input.cancelPendingBottomScroll();
      setHighlightEventId(targetId);
      if (clearHighlightTimerRef.current != null) {
        window.clearTimeout(clearHighlightTimerRef.current);
      }
      clearHighlightTimerRef.current = window.setTimeout(() => {
        clearHighlightTimerRef.current = null;
        setHighlightEventId((current) => (current === targetId ? "" : current));
      }, 2200);

      if (input.shouldVirtualize) {
        input.scrollToIndexStable(index);
        return;
      }
      const container = input.parentRef.current;
      const row = input.getMessageRowById(targetId);
      if (!container || !row) {
        showNotice(input.missingTargetMessage);
        return;
      }
      const top = Math.max(
        0,
        row.offsetTop - Math.max(0, (container.clientHeight - row.offsetHeight) / 2),
      );
      container.scrollTo({ top, behavior: "auto" });
      input.onScrollTopChange(top);
    },
    [cancelReplyRead, showNotice],
  );

  useEffect(
    () => () => {
      cancelReplyRead();
      if (clearHighlightTimerRef.current != null) {
        window.clearTimeout(clearHighlightTimerRef.current);
      }
      if (clearNoticeTimerRef.current != null) window.clearTimeout(clearNoticeTimerRef.current);
    },
    [cancelReplyRead],
  );

  return {
    replyJumpHighlightId: highlightEventId,
    replyJumpNotice: notice,
    openReplyTarget,
    cancelReplyRead,
  };
}
