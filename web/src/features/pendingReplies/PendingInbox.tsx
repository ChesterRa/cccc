import {
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { MessageBubble } from "../../components/MessageBubble";
import { AttachmentLightbox } from "../../components/messageBubble/AttachmentLightbox";
import { MobileSidebarKey } from "../../components/layout/MobileSidebarKey";
import { ChevronLeftIcon } from "../../components/Icons";
import { IconButton } from "../../components/ui/icon-button";
import { UnderlineTabs } from "../../components/ui/underline-tabs";
import { useAttachmentPreviewStore } from "../../stores/useAttachmentPreviewStore";
import { useGroupStore } from "../../stores/useGroupStore";
import { useUIStore } from "../../stores/useUIStore";
import type { Actor, GroupMeta, LedgerEvent, Task } from "../../types";
import {
  inboxGroupOrder,
  inboxListed,
  inboxReadable,
  inboxStillOpen,
  inboxTasks,
  inboxUnknown,
} from "./inbox";
import { aggregatePendingIndicator, pendingIndicator } from "./indicator";
import { PendingIndicatorText } from "./PendingIndicator";
import { nowSummary, snoozedRequestKey, snoozedRows, snoozeWritable } from "./snooze";
import { SnoozedList } from "./SnoozedList";
import { SnoozeMenu } from "./SnoozeMenu";
import { PendingReplyStoreContext, replyKey } from "./store";
import type { Summary } from "./usePendingSummary";
import { usePendingPages } from "./usePendingPages";
import { UserTaskRow } from "./UserTaskRow";
import { useVisiblePendingSummary } from "./useVisiblePendingSummary";

// Cards here belong to Groups that are not selected: names come from each message's own
// snapshot, never from the selected Group's members.
const NO_ACTORS: Actor[] = [];
const NO_ACTOR_MAP = new Map<string, Actor>();
const NO_NAMES = new Map<string, string>();
const NO_TASKS = new Map<string, Task>();

type Shown = Map<string, string>;

/**
 * No Group's conversation is on screen here, so neither is its attachment viewer: a picture
 * opened in this list, from whichever Group's card, is shown by this one. The resource panel
 * belongs to a conversation, so it is not offered.
 */
function InboxAttachmentViewer({ isDark }: { isDark: boolean }) {
  const groupId = useAttachmentPreviewStore((state) => state.viewing?.panelGroupId ?? "");
  return groupId ? (
    <AttachmentLightbox groupId={groupId} isDark={isDark} canOpenInPanel={false} />
  ) : null;
}

/**
 * One request in Now, with Snooze in its head. The clock waits while an answer is on its way:
 * the answer decides the request first.
 */
function InboxRequestCard({
  event,
  groupId,
  isDark,
  groupLabelById,
  readOnly,
  canSnooze,
  onViewContext,
  onRefresh,
}: {
  event: LedgerEvent;
  groupId: string;
  isDark: boolean;
  groupLabelById: Record<string, string>;
  readOnly: boolean;
  canSnooze: boolean;
  onViewContext: (eventId: string) => void;
  onRefresh: () => void;
}) {
  const store = useContext(PendingReplyStoreContext);
  const id = String(event.id);
  const key = replyKey(groupId, id);
  const subscribe = useCallback(
    (onChange: () => void) => store?.subscribe(onChange) ?? (() => {}),
    [store],
  );
  const answering = useSyncExternalStore(
    subscribe,
    () => !!store?.getState().entries[key]?.attempt,
  );
  // The same element while nothing changes, so the card does not draw again on every refresh.
  const headAction = useMemo(
    () =>
      canSnooze && !readOnly ? (
        <SnoozeMenu
          groupId={groupId}
          target={{ kind: "request", id }}
          until={null}
          disabled={answering}
          onChanged={onRefresh}
        />
      ) : null,
    [answering, canSnooze, groupId, id, onRefresh, readOnly],
  );
  return (
    <MessageBubble
      event={event}
      actorById={NO_ACTOR_MAP}
      actors={NO_ACTORS}
      displayNameMap={NO_NAMES}
      agentState={null}
      taskById={NO_TASKS}
      isDark={isDark}
      // Rows from before a failed read keep their text for context and offer no
      // answer, also while a retry is on its way.
      readOnly={readOnly}
      groupId={groupId}
      groupLabelById={groupLabelById}
      onViewContext={onViewContext}
      headAction={headAction}
    />
  );
}

function InboxSection({
  group,
  summary,
  isDark,
  groupLabelById,
  shown,
  onOpenGroup,
  onOpenMessage,
  onRefresh,
  onOpenTaskDetails,
  onViewTaskConversation,
}: {
  group: GroupMeta;
  summary: Summary | undefined;
  isDark: boolean;
  groupLabelById: Record<string, string>;
  shown: Shown;
  onOpenGroup: (groupId: string) => void;
  onOpenMessage: (groupId: string, eventId: string) => void;
  onOpenTaskDetails: (groupId: string, taskId: string) => void;
  onRefresh: () => void;
  onViewTaskConversation: (
    groupId: string,
    taskId: string,
    title: string,
    memberId: string,
  ) => void;
}) {
  const { t } = useTranslation(["layout", "chat", "common"]);
  const groupId = String(group.group_id || "").trim();
  const title = String(group.title || "").trim() || groupId;
  // Now leaves out what was put off; while the snooze state cannot be read, it shows everything.
  const now = nowSummary(summary);
  const view = summary?.snooze && summary.snooze.state !== "unknown" ? "now" : undefined;
  const snoozedKey = snoozedRequestKey(summary);
  const snoozedIds = useMemo(
    () => new Set<string>(snoozedKey ? (JSON.parse(snoozedKey) as string[]) : []),
    [snoozedKey],
  );
  const canSnooze = snoozeWritable(summary);
  // Requests are read only when the summary lists some; tasks come with the summary itself.
  const pages = usePendingPages(groupId, inboxReadable(now), view, snoozedKey);
  const tasks = inboxTasks(now);
  const groupStopped = group.state === "paused" || group.state === "stopped";
  // A request snoozed since its page was read leaves at once, before the page is read again.
  const events = useMemo(
    () =>
      pages.events.filter(
        (event) => event.id && inboxStillOpen(event) && !snoozedIds.has(event.id),
      ),
    [pages.events, snoozedIds],
  );
  // Answers confirmed while a card was on screen get one notice, even once its section is gone.
  useEffect(() => {
    for (const event of events) shown.set(replyKey(groupId, event.id!), title);
  }, [events, groupId, shown, title]);
  // The same way into the conversation as the Group's own filtered views, here into its Group.
  const viewInGroup = useCallback(
    (eventId: string) => onOpenMessage(groupId, eventId),
    [groupId, onOpenMessage],
  );
  const viewTaskConversation = useCallback(
    (taskId: string, taskTitle: string, memberId: string) =>
      onViewTaskConversation(groupId, taskId, taskTitle, memberId),
    [groupId, onViewTaskConversation],
  );
  const indicator = pendingIndicator(summary);
  const titleId = `pending-inbox-${groupId}`;

  if (!tasks.length && pages.loaded && !pages.error && events.length === 0) return null;
  return (
    <section
      aria-labelledby={titleId}
      className="flex flex-col gap-3"
      data-pending-inbox-group={groupId}
    >
      <h2 id={titleId} className="flex min-w-0 items-center gap-2 text-sm font-semibold">
        <button
          type="button"
          className="min-h-9 min-w-0 truncate text-left text-[var(--color-text-primary)] hover:underline"
          onClick={() => onOpenGroup(groupId)}
        >
          {title}
        </button>
        {indicator ? <PendingIndicatorText indicator={indicator} /> : null}
      </h2>
      {pages.error ? (
        <div
          role="status"
          className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]"
        >
          <span>
            {pages.accessDenied
              ? t("pendingInboxGroupUnavailable")
              : t(
                  pages.daemonUnsupported
                    ? "chat:pendingReply.daemonUnsupported"
                    : "chat:pendingReply.loadFailed",
                )}
          </span>
          {pages.accessDenied ? null : (
            <button type="button" className="min-h-9 underline" onClick={pages.refresh}>
              {t("common:retry")}
            </button>
          )}
        </div>
      ) : null}
      {!pages.loaded && pages.loading ? (
        <div role="status" className="text-xs text-[var(--color-text-tertiary)]">
          {t("common:loading")}
        </div>
      ) : null}
      {events.length ? (
        <ul className="flex flex-col gap-4">
          {events.map((event) => (
            <li
              key={event.id}
              tabIndex={-1}
              data-pending-inbox-card={event.id}
              // The band whose hover or focus shows the message's actions (chatMessage.css), not
              // a row of the conversation, which scripts find by data-message-row="true".
              data-message-row=""
              className="outline-none"
            >
              <InboxRequestCard
                event={event}
                groupId={groupId}
                isDark={isDark}
                groupLabelById={groupLabelById}
                readOnly={pages.unverified}
                canSnooze={canSnooze}
                onViewContext={viewInGroup}
                onRefresh={onRefresh}
              />
            </li>
          ))}
        </ul>
      ) : null}
      {pages.hasMore && !pages.error ? (
        <button
          type="button"
          className="min-h-9 self-start text-xs underline"
          disabled={pages.loading}
          onClick={() => void pages.loadMore()}
        >
          {t("pendingInboxShowMore")}
        </button>
      ) : null}
      {tasks.length ? (
        <ul className="flex flex-col gap-4">
          {tasks.map((item) => (
            <li
              key={item.taskId}
              tabIndex={-1}
              data-pending-inbox-card={`task:${item.taskId}`}
              className="outline-none"
            >
              <UserTaskRow
                groupId={groupId}
                groupStopped={groupStopped}
                item={item}
                isDark={isDark}
                groupLabelById={groupLabelById}
                onViewContext={viewInGroup}
                onChanged={onRefresh}
                onOpenTaskDetails={onOpenTaskDetails}
                onViewConversation={viewTaskConversation}
                canSnooze={canSnooze}
              />
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}

/** Requests waiting for the user in every Group this page can see, answered in place. */
export function PendingInbox({
  otherInstances = false,
  onBack,
  orderedGroups,
  archivedGroupIds,
  isDark,
  groupLabelById,
  onOpenSidebar,
  chetAttention,
  voiceMenuKey,
  voiceStatusBar,
  onOpenGroup,
  onOpenMessage,
  onOpenTaskDetails,
  onViewTaskConversation,
}: {
  /** Other instances are connected, so an empty list here must not speak for them. */
  otherInstances?: boolean;
  onBack?: () => void;
  orderedGroups: readonly GroupMeta[];
  archivedGroupIds: readonly string[];
  isDark: boolean;
  groupLabelById: Record<string, string>;
  onOpenSidebar: () => void;
  chetAttention?: boolean;
  voiceMenuKey?: ReactNode;
  voiceStatusBar?: ReactNode;
  onOpenGroup: (groupId: string) => void;
  onOpenMessage: (groupId: string, eventId: string) => void;
  onOpenTaskDetails: (groupId: string, taskId: string) => void;
  /** Opens a task's conversation in its Group, addressed to the given member when there is one. */
  onViewTaskConversation: (
    groupId: string,
    taskId: string,
    title: string,
    memberId: string,
  ) => void;
}) {
  const { t } = useTranslation(["layout", "chat", "common"]);
  const summary = useVisiblePendingSummary();
  const store = useContext(PendingReplyStoreContext);
  const groups = useMemo(
    () => inboxGroupOrder(orderedGroups, archivedGroupIds),
    [orderedGroups, archivedGroupIds],
  );
  const shownRef = useRef<Shown>(new Map());
  const listRef = useRef<HTMLDivElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    if (!store) return;
    return store.subscribe((state, previous) => {
      for (const [key, title] of shownRef.current) {
        if (state.entries[key]?.confirmed && !previous.entries[key]?.confirmed)
          useUIStore
            .getState()
            .showNotice({ message: t("pendingInboxAnswered", { group: title }) });
      }
    });
  }, [store, t]);

  // A card that leaves while it holds focus hands it to the next card, or to the heading.
  useEffect(() => {
    const root = listRef.current;
    if (!root) return;
    let lastIndex: number | null = null;
    const cards = () => Array.from(root.querySelectorAll<HTMLElement>("[data-pending-inbox-card]"));
    // Remembers the focused card's position, which cards leaving above it also change.
    const remember = (target: Element | null) => {
      const card = target?.closest<HTMLElement>("[data-pending-inbox-card]");
      lastIndex = card && root.contains(card) ? cards().indexOf(card) : null;
    };
    const onFocusIn = (event: FocusEvent) => remember(event.target as Element | null);
    const observer = new MutationObserver(() => {
      if (lastIndex === null) return;
      const active = document.activeElement;
      if (active && active !== document.body) {
        remember(active);
        return;
      }
      const list = cards();
      const index = Math.min(lastIndex, list.length - 1);
      const next = index >= 0 ? list[index] : undefined;
      (next ?? headingRef.current)?.focus();
      lastIndex = next ? index : null;
    });
    root.addEventListener("focusin", onFocusIn);
    observer.observe(root, { childList: true, subtree: true });
    return () => {
      root.removeEventListener("focusin", onFocusIn);
      observer.disconnect();
    };
  }, []);

  const openGroup = useCallback((groupId: string) => onOpenGroup(groupId), [onOpenGroup]);
  const refreshSummary = summary?.refresh;
  const refresh = useCallback(() => refreshSummary?.(), [refreshSummary]);
  const summaries = summary?.summaries ?? {};
  const total = summary
    ? aggregatePendingIndicator(
        summaries,
        groups.map((group) => group.group_id),
      )
    : null;
  const daemonUnsupported = groups.some((group) => summaries[group.group_id]?.daemonUnsupported);
  // Now lists what counts; what was put off waits under Snoozed until it comes back.
  const readable = groups.filter((group) => inboxListed(nowSummary(summaries[group.group_id])));
  const unknown = groups.filter((group) => inboxUnknown(nowSummary(summaries[group.group_id])));
  const snoozed = snoozedRows(groups, summaries);
  const snoozeUnknown = groups.some(
    (group) => summaries[group.group_id]?.snooze?.state === "unknown",
  );
  const [tab, setTab] = useState<"now" | "snoozed">("now");
  // The tabs are there only while something is snoozed; the last one back returns to Now.
  const showTabs = snoozed.length > 0;
  const shownTab = showTabs ? tab : "now";
  useEffect(() => {
    if (!showTabs) setTab("now");
  }, [showTabs]);
  const openMessage = useCallback(
    (groupId: string, eventId: string) => onOpenMessage(groupId, eventId),
    [onOpenMessage],
  );
  const allUnknown = groups.length > 0 && unknown.length === groups.length;
  // Without the Group list nobody knows whether something waits. The notice that the list could
  // not be read, shown beside this view, has the way to read it again.
  const missingGroups = useGroupStore((state) => !groups.length && !state.groupsLoaded);
  const failedGroups = useGroupStore((state) => state.initialGroupsFailed) && missingGroups;
  const unread = missingGroups || groups.some((group) => summaries[group.group_id]?.unread);

  return (
    <div className="flex h-full min-h-0 flex-col" data-pending-inbox>
      <div className="flex h-12 shrink-0 items-center gap-2 border-b border-[var(--glass-border-subtle)] px-3">
        {onBack ? (
          <IconButton label={t("common:back")} onClick={onBack} variant="ghost" size="touch">
            <ChevronLeftIcon size={18} />
          </IconButton>
        ) : (
          <MobileSidebarKey onOpenSidebar={onOpenSidebar} chetAttention={chetAttention} />
        )}
        {voiceMenuKey}
        <h1
          ref={headingRef}
          tabIndex={-1}
          className="min-w-0 truncate text-base font-semibold text-[var(--color-text-primary)] outline-none"
        >
          {t("pendingInbox")}
        </h1>
        {total ? <PendingIndicatorText indicator={total} /> : null}
      </div>
      {voiceStatusBar}
      {/* A list that never pans sideways: your own message's outline reaches past its column,
          while wide tables and code scroll inside their message. */}
      <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-4 py-4">
        {/* The conversation's column, so cards measure it as they do there: their rules end at
            its edge and their actions keep its places (lcd.css). */}
        <div className="chat-reading-width mx-auto flex flex-col gap-6" data-message-column>
          {showTabs ? (
            <UnderlineTabs
              ariaLabel={t("pendingInbox")}
              idBase="pending-inbox"
              tabs={[
                { id: "now", label: t("pendingInboxNow"), panelId: "pending-inbox-panel" },
                {
                  id: "snoozed",
                  label: t("pendingInboxSnoozed", { count: snoozed.length }),
                  panelId: "pending-inbox-panel",
                },
              ]}
              activeId={shownTab}
              onChange={(id) => setTab(id === "snoozed" ? "snoozed" : "now")}
            />
          ) : null}
          {shownTab === "snoozed" ? (
            <div
              id="pending-inbox-panel"
              role="tabpanel"
              aria-labelledby="pending-inbox-tab-snoozed"
            >
              <SnoozedList
                rows={snoozed}
                onOpenMessage={openMessage}
                onOpenTaskDetails={onOpenTaskDetails}
                onRefresh={refresh}
              />
            </div>
          ) : daemonUnsupported ? (
            <p role="status" className="text-sm text-[var(--color-text-secondary)]">
              {t("chat:pendingReply.daemonUnsupported")}
            </p>
          ) : allUnknown || failedGroups ? (
            <div
              role="status"
              className="flex items-center gap-2 text-sm text-[var(--color-text-secondary)]"
            >
              <span>{t("pendingInboxUnavailable")}</span>
              {allUnknown ? (
                <button type="button" className="min-h-9 underline" onClick={summary?.refresh}>
                  {t("common:retry")}
                </button>
              ) : null}
            </div>
          ) : (
            <>
              {snoozeUnknown ? (
                <p
                  role="status"
                  className="text-sm text-[var(--color-text-secondary)]"
                  data-snooze-unknown=""
                >
                  {t("snoozeUnavailable")}
                </p>
              ) : null}
              {readable.map((group) => (
                <InboxSection
                  key={group.group_id}
                  group={group}
                  summary={summaries[group.group_id]}
                  isDark={isDark}
                  groupLabelById={groupLabelById}
                  shown={shownRef.current}
                  onOpenGroup={openGroup}
                  onOpenMessage={onOpenMessage}
                  onRefresh={refresh}
                  onOpenTaskDetails={onOpenTaskDetails}
                  onViewTaskConversation={onViewTaskConversation}
                />
              ))}
              {unknown.map((group) => (
                <div
                  key={group.group_id}
                  role="status"
                  className="flex min-w-0 items-center gap-2 text-sm text-[var(--color-text-secondary)]"
                  data-pending-inbox-unknown={group.group_id}
                >
                  <button
                    type="button"
                    className="min-h-9 min-w-0 truncate text-left font-semibold text-[var(--color-text-primary)] hover:underline"
                    onClick={() => openGroup(group.group_id)}
                  >
                    {String(group.title || "").trim() || group.group_id}
                  </button>
                  <span className="shrink-0">{t("pendingInboxGroupUnavailable")}</span>
                  <button
                    type="button"
                    className="min-h-9 shrink-0 underline"
                    onClick={summary?.refresh}
                  >
                    {t("common:retry")}
                  </button>
                </div>
              ))}
              {readable.length === 0 && unknown.length === 0 ? (
                <p
                  role={unread ? "status" : undefined}
                  className="break-words py-8 text-center text-sm text-[var(--color-text-secondary)]"
                >
                  {unread
                    ? t("common:loading")
                    : // With something snoozed, nothing here needs you now; it is not all done.
                      t(
                        showTabs
                          ? otherInstances
                            ? "pendingInboxNowEmptyHere"
                            : "pendingInboxNowEmpty"
                          : otherInstances
                            ? "pendingInboxEmptyHere"
                            : "pendingInboxEmpty",
                      )}
                </p>
              ) : null}
            </>
          )}
        </div>
      </div>
      <InboxAttachmentViewer isDark={isDark} />
    </div>
  );
}
