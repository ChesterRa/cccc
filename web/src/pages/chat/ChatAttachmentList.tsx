import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { LcdSpinner } from "../../components/LcdSpinner";
import { MessageAttachments } from "../../components/messageBubble/MessageAttachments";
import { messageBlobAttachments } from "../../components/messageBubble/attachmentPreviewItems";
import { MessageRowHeader, MessageRowSnippet } from "../../components/messageRow/MessageRowSummary";
import {
  messageRowRecipients,
  messageRowText,
  useMessageRowNames,
} from "../../components/messageRow/messageRowParts";
import { VirtualMessageListEmptyState } from "../../components/virtualMessageList/VirtualMessageListEmptyState";
import { useAttachmentMessages } from "../../hooks/chat/useAttachmentMessages";
import type { Actor, LedgerEvent } from "../../types";
import { isRedundantWecomImagePlaceholder } from "../../utils/messageAttachments";
import { formatFullTime, formatTime } from "../../utils/time";

// Older pages are read a little before the end of the list comes into view.
const LOAD_AHEAD_PX = 400;

/** The first row in view and its distance from the top of the view. */
function firstRowInView(node: HTMLElement): { id: string; top: number } | null {
  for (const row of Array.from(node.querySelectorAll<HTMLElement>("[data-attachment-row]"))) {
    if (row.offsetTop + row.offsetHeight > node.scrollTop) {
      return { id: row.dataset.attachmentRow || "", top: row.offsetTop - node.scrollTop };
    }
  }
  return null;
}

/**
 * The Attachments view: every message with attachments in the Group's history, newest first,
 * one row each with its text and attachments. A row's attachments open as they do in the chat;
 * Show in chat opens the message in its place, and coming back returns the list where it was,
 * with focus on the row's key. Opened from its tab, the list starts at the newest.
 */
export function ChatAttachmentList({
  groupId,
  senders,
  loadedEvents,
  actors,
  groupLabelById,
  isDark,
  readOnly,
  bottomInsetPx,
  onShowInConversation,
}: {
  groupId: string;
  senders: readonly string[];
  loadedEvents: readonly LedgerEvent[];
  actors: Actor[];
  /** Group titles by ID, for naming the sender of a copy from another Group. */
  groupLabelById: Record<string, string>;
  isDark: boolean;
  readOnly: boolean;
  /** The height of what floats over the bottom of the list, such as the member dock. */
  bottomInsetPx: number;
  onShowInConversation: (eventId: string) => void;
}) {
  const { t, i18n } = useTranslation("chat");
  const list = useAttachmentMessages(groupId, senders, loadedEvents);
  const { nameOf, senderOf } = useMessageRowNames(groupId, actors, groupLabelById);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const sentinelRef = useRef<HTMLDivElement | null>(null);
  // The first row in view and its distance from the top, kept while rows join above it.
  const anchorRef = useRef<{ id: string; top: number } | null>(null);
  // A place given back before the list can reach it, as when the member dock is measured
  // after the list comes back; it is reached once the dock's height is known. `landed` is where
  // setting it stopped, since the browser reports that scroll like the reader's own.
  const unreachedPlaceRef = useRef<{ target: number; landed: number } | null>(null);
  const frameRef = useRef(0);
  const { events, hasMore, loaded, loadMore, leaveFor, takeReturn } = list;

  const recordPlace = useCallback(() => {
    const node = scrollRef.current;
    if (!node) return;
    // At the top, rows that join show.
    if (node.scrollTop <= 0) {
      anchorRef.current = null;
      return;
    }
    const row = firstRowInView(node);
    if (row) anchorRef.current = row;
  }, []);

  useEffect(() => () => cancelAnimationFrame(frameRef.current), []);

  // Puts the list at a place, or as near to it as the list reaches for now.
  const reachPlace = useCallback(
    (node: HTMLElement, target: number) => {
      node.scrollTop = target;
      unreachedPlaceRef.current =
        node.scrollTop < target ? { target, landed: node.scrollTop } : null;
      recordPlace();
    },
    [recordPlace],
  );

  // Back from a message's place in the chat, the list opens where the reader left it, with
  // focus on the key that left; the page's own way back has nothing in the list to focus.
  useLayoutEffect(() => {
    const node = scrollRef.current;
    anchorRef.current = null;
    unreachedPlaceRef.current = null;
    const place = takeReturn();
    if (!node) return;
    // Another Group or sender filter starts at the newest.
    if (!place) {
      node.scrollTop = 0;
      return;
    }
    // Messages that arrived meanwhile join above, so the place is the row that was first in
    // view; if that row is gone, the list started again from the newest.
    const anchor = place.anchor;
    const row = anchor
      ? node.querySelector<HTMLElement>(`[data-attachment-row="${CSS.escape(anchor.id)}"]`)
      : null;
    reachPlace(node, row && anchor ? row.offsetTop - anchor.top : 0);
    // That row stays where it is while more rows join above, at the top too, until the reader
    // scrolls: the reader came back to it, not to the newest.
    if (row && anchor) anchorRef.current = { id: anchor.id, top: row.offsetTop - node.scrollTop };
    node
      .querySelector<HTMLElement>(
        `[data-attachment-row="${CSS.escape(place.eventId)}"] [data-show-in-chat]`,
      )
      ?.focus({ preventScroll: true });
  }, [list.key, reachPlace, takeReturn]);

  useLayoutEffect(() => {
    const node = scrollRef.current;
    const place = unreachedPlaceRef.current;
    if (node && place) reachPlace(node, place.target);
  }, [bottomInsetPx, reachPlace]);

  // Rows that join at the top keep the rows in view where they were. If the row in view is
  // gone, the list started again from the newest, and so does the reader.
  const firstId = events[0]?.id ?? "";
  useLayoutEffect(() => {
    const node = scrollRef.current;
    const anchor = anchorRef.current;
    if (!node || !anchor) return;
    const row = node.querySelector<HTMLElement>(`[data-attachment-row="${CSS.escape(anchor.id)}"]`);
    if (!row) {
      node.scrollTop = 0;
      anchorRef.current = null;
      return;
    }
    const shift = row.offsetTop - node.scrollTop - anchor.top;
    if (shift) node.scrollTop += shift;
  }, [firstId]);

  // Reaching the end reads the next older page, and a page whose rows leave the end in view
  // reads another. A page that adds no rows waits for the end to come into view again, so
  // nothing keeps reading on its own.
  const loadingOlder = list.loading === "older";
  const olderFailed = list.error === "older";
  useEffect(() => {
    const node = scrollRef.current;
    const sentinel = sentinelRef.current;
    if (!node || !sentinel || !hasMore || olderFailed) return;
    if (typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) loadMore();
      },
      { root: node, rootMargin: `0px 0px ${LOAD_AHEAD_PX}px 0px` },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [events.length, hasMore, loadMore, olderFailed]);

  const failedLine = (
    <div
      role="status"
      className="flex items-center gap-2 px-2.5 py-2 text-xs text-[var(--color-text-secondary)]"
    >
      <span>{t("attachmentsView.loadFailed")}</span>
      <button type="button" className="min-h-9 underline" onClick={list.retry}>
        {t("common:retry")}
      </button>
    </div>
  );

  let content;
  if (!loaded) {
    content = list.error ? (
      <div className="flex h-full flex-col items-center justify-center pb-20">{failedLine}</div>
    ) : (
      <VirtualMessageListEmptyState
        isLoadingHistory
        hasMoreHistory={false}
        isFilteredEmpty={false}
      />
    );
  } else if (!events.length) {
    content = (
      <>
        {list.error ? failedLine : null}
        <VirtualMessageListEmptyState
          isLoadingHistory={false}
          hasMoreHistory={false}
          isFilteredEmpty={senders.length > 0}
          emptyMessage={senders.length ? undefined : t("attachmentsView.empty")}
        />
      </>
    );
  } else {
    content = (
      <div className="chat-reading-width">
        {list.error === "head" ? failedLine : null}
        <ol className="divide-y divide-[var(--glass-border-subtle)]" data-attachment-rows>
          {events.map((event) => {
            const id = String(event.id || "");
            const data = (event.data ?? {}) as {
              attachments?: unknown;
              client_id?: unknown;
              source_platform?: unknown;
            };
            const senderId = String(event.by || "").trim();
            const senderName = senderOf(event) || "—";
            const attachments = messageBlobAttachments(data.attachments);
            const rawText = messageRowText(event);
            // An IM's stand-in text for a picture says nothing the thumbnail does not.
            const text = isRedundantWecomImagePlaceholder(
              rawText,
              attachments,
              typeof data.source_platform === "string" ? data.source_platform : "",
            )
              ? ""
              : rawText.replace(/\s+/g, " ").trim();
            const clientId = typeof data.client_id === "string" ? data.client_id.trim() : "";
            return (
              <li key={id} className="min-w-0 px-2.5 py-2" data-attachment-row={id}>
                <MessageRowHeader
                  sender={senderName}
                  recipients={messageRowRecipients(event).map(nameOf)}
                  time={formatTime(event.ts, i18n?.language)}
                  fullTime={formatFullTime(event.ts)}
                  trailing={
                    readOnly ? null : (
                      <button
                        type="button"
                        className="lcd-row-jump ml-1 shrink-0"
                        data-show-in-chat
                        onClick={() => {
                          const node = scrollRef.current;
                          // Recorded at the top too: coming back is to this row, not the newest.
                          leaveFor({ eventId: id, anchor: node ? firstRowInView(node) : null });
                          onShowInConversation(id);
                        }}
                      >
                        {t("showInConversation")}
                      </button>
                    )
                  }
                />
                {text ? <MessageRowSnippet>{text}</MessageRowSnippet> : null}
                <MessageAttachments
                  compact
                  attachments={attachments}
                  // A copy from another Group keeps its files in the Group it came from.
                  blobGroupId={String(event.group_id || "").trim() || groupId}
                  panelGroupId={groupId}
                  sender={senderName}
                  sentAt={event.ts}
                  isUserMessage={false}
                  isDark={isDark}
                  // The message's own key in the chat, so a preview opened here steps through
                  // the same list as one opened there.
                  attachmentKeyPrefix={senderId === "user" && clientId ? `client:${clientId}` : id}
                  sourceEventId={id}
                  downloadTitle={(name) => t("download", { name })}
                />
              </li>
            );
          })}
        </ol>
        {olderFailed ? (
          failedLine
        ) : hasMore ? (
          <div
            ref={sentinelRef}
            className="flex min-h-11 items-center justify-center gap-2 text-xs text-[var(--color-text-secondary)]"
            data-attachment-rows-end
          >
            {loadingOlder ? (
              <>
                <LcdSpinner className="h-4 w-4" />
                <span>{t("loadingHistory")}</span>
              </>
            ) : null}
          </div>
        ) : null}
      </div>
    );
  }

  return (
    <div
      ref={scrollRef}
      className="relative min-h-0 flex-1 overflow-y-auto px-3 pt-1 [overflow-anchor:none] sm:px-4"
      style={{ paddingBottom: bottomInsetPx + 8 }}
      role="region"
      aria-label={t("filterAttachments")}
      aria-busy={list.loading !== null}
      data-attachment-list
      onScroll={(event) => {
        // The reader's own scrolling replaces a place not yet reached; the scroll that setting
        // the place made keeps it.
        if (unreachedPlaceRef.current?.landed !== event.currentTarget.scrollTop)
          unreachedPlaceRef.current = null;
        cancelAnimationFrame(frameRef.current);
        frameRef.current = requestAnimationFrame(recordPlace);
      }}
    >
      {content}
    </div>
  );
}
