import { cloneElement, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import type { Actor } from "../../types";
import { useUIStore } from "../../stores";
import { getChatSession } from "../../stores/useUIStore";
import { RuntimeInspectorModal } from "../../components/modals/RuntimeInspectorModal";
import { ErrorBoundary } from "../../components/ErrorBoundary";
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  TerminalLayoutIcon,
  WorkGridIcon,
  WorkMessagesIcon,
} from "../../components/Icons";
import { SelectMenu } from "../../components/ui/select-menu";
import {
  setTerminalPaneLimit,
  TERMINAL_PANE_LIMITS,
  useTerminalPaneLimit,
  type TerminalPaneLimit,
} from "../../stores/terminalPaneLimit";
import { terminalPageLayout } from "./groupWorkLayout";
import { useRetainedRuntimeActors, type RuntimeActorRenderer } from "./useRetainedRuntimeActors";
import { isRuntimeUnobservable } from "../../utils/terminalWorkingState";
import {
  getTerminalProgramReport,
  isUnmanagedTerminalRunning,
} from "../../utils/terminalProgramStatus";
import { GroupTerminalPane } from "../../features/groupTerminal/GroupTerminalPane";
import {
  GROUP_TERMINAL_TAB,
  useGroupTerminalAvailable,
} from "../../features/groupTerminal/groupTerminalAccess";
import { useGroupTerminal } from "../../features/groupTerminal/groupTerminalStore";
export type { RuntimeActorView, RuntimeActorRenderer } from "./useRetainedRuntimeActors";
const NOOP = () => {};

function needsAttention(actor: Actor): boolean {
  // A running terminal that CCCC cannot observe reports "waiting" as a fallback, not as a
  // request; only the terminal program's own report can say that it waits for the user.
  if (isUnmanagedTerminalRunning(actor)) {
    const state = getTerminalProgramReport(actor)?.state;
    return state === "blocked" || state === "error";
  }
  return (
    actor.effective_working_state === "waiting" ||
    actor.effective_working_state === "stuck" ||
    actor.effective_working_state === "error" ||
    isRuntimeUnobservable(actor)
  );
}

type Props = {
  groupId: string;
  actors: Actor[];
  availableGroupIds: string[];
  readOnly?: boolean;
  activeActorId?: string;
  isDark: boolean;
  isVisible: boolean;
  covered?: boolean;
  loading: boolean;
  workControlsHost: HTMLElement | null;
  sidePanelControlsHost: HTMLElement | null;
  isSmallScreen: boolean;
  sidePanelControls?: ReactNode;
  onInspectActor: (actorId: string) => void;
  renderActor: RuntimeActorRenderer;
  children: ReactNode;
};

export function GroupWorkArea({
  groupId,
  actors,
  availableGroupIds,
  readOnly = false,
  activeActorId,
  isDark,
  isVisible,
  covered = false,
  loading,
  workControlsHost,
  sidePanelControlsHost,
  isSmallScreen,
  sidePanelControls,
  onInspectActor,
  renderActor,
  children,
}: Props) {
  const { t } = useTranslation("chat");
  const session = useUIStore((state) => getChatSession(groupId, state.chatSessions));
  const setView = useUIStore((state) => state.setGroupWorkView);
  const setPage = useUIStore((state) => state.setGroupTerminalPage);
  const root = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const tiled = session.workView === "terminals";
  const paneLimit = useTerminalPaneLimit();
  // The Group terminal is not a member: it joins the grid after them while it runs.
  const terminalAvailable = useGroupTerminalAvailable() && !readOnly;
  const terminalRunning = useGroupTerminal(groupId).running;
  const terminalInGrid = terminalAvailable && terminalRunning;
  const terminalShown =
    terminalAvailable && (terminalInGrid || activeActorId === GROUP_TERMINAL_TAB);
  const paneIds = useMemo(
    () => [...actors.map((actor) => actor.id), ...(terminalInGrid ? [GROUP_TERMINAL_TAB] : [])],
    [actors, terminalInGrid],
  );
  const { page, pageCount, pageSize, start } = terminalPageLayout(
    paneIds.length,
    session.terminalPage,
    size.width,
    size.height,
    paneLimit,
  );
  // Do not attach PTYs to a provisional grid before its available size is known.
  const pagePaneIds =
    size.width > 0 && size.height > 0 ? paneIds.slice(start, start + pageSize) : [];
  const pageIds = new Set(pagePaneIds);
  const entries = useRetainedRuntimeActors({
    groupId,
    actors,
    loading,
    readOnly,
    renderActor,
    availableGroupIds,
    visibleActorIds:
      isVisible && !covered
        ? [
            ...new Set([
              ...(tiled ? pagePaneIds.filter((id) => id !== GROUP_TERMINAL_TAB) : []),
              ...(activeActorId && activeActorId !== GROUP_TERMINAL_TAB ? [activeActorId] : []),
            ]),
          ]
        : [],
  });
  // Retention order changes when Web Models unmount; placement follows the Group.
  const actorOrder = new Map(actors.map((actor, index) => [actor.id, index]));
  const entryPosition = (entry: (typeof entries)[number]) =>
    entry.groupId === groupId ? (actorOrder.get(entry.actorId) ?? actors.length) : actors.length;
  const orderedEntries = [...entries].sort(
    (left, right) => entryPosition(left) - entryPosition(right),
  );

  const layoutRef = useRef({ paneIds, pageSize, start, loading, paneLimit });
  const measured = useRef(false);
  // Opening the layout menu moves focus into it, so remember the pane that had it last.
  // The area is reused across Groups, and Actor IDs repeat between Groups.
  const lastFocused = useRef({ groupId: "", actorId: "" });
  useEffect(() => {
    layoutRef.current = { paneIds, pageSize, start, loading, paneLimit };
  }, [paneIds, pageSize, start, loading, paneLimit]);

  useEffect(() => {
    const element = root.current;
    if (!element) return;
    const update = () => {
      const nextWidth = element.clientWidth;
      const nextHeight = element.clientHeight;
      if (nextWidth <= 0 || nextHeight <= 0) return;
      const previous = layoutRef.current;
      const nextSize = terminalPageLayout(
        previous.paneIds.length,
        0,
        nextWidth,
        nextHeight,
        previous.paneLimit,
      ).pageSize;
      if (
        measured.current &&
        nextSize !== previous.pageSize &&
        !previous.loading &&
        previous.paneIds.length
      ) {
        const focused = document.activeElement?.closest<HTMLElement>("[data-runtime-actor-id]");
        const index =
          focused && element.contains(focused)
            ? previous.paneIds.indexOf(focused.dataset.runtimeActorId || "")
            : -1;
        setPage(groupId, Math.floor((index >= 0 ? index : previous.start) / nextSize));
      }
      measured.current = true;
      setSize((current) =>
        current.width === nextWidth && current.height === nextHeight
          ? current
          : { width: nextWidth, height: nextHeight },
      );
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => observer.disconnect();
  }, [groupId, setPage]);

  const focusActor = (actorId: string) => {
    requestAnimationFrame(() => {
      const pane = root.current?.querySelector<HTMLElement>(
        `[data-runtime-group-id="${CSS.escape(groupId)}"][data-runtime-actor-id="${CSS.escape(actorId)}"]`,
      );
      (pane?.querySelector<HTMLElement>(".xterm-helper-textarea") || pane)?.focus();
    });
  };
  const chooseActor = (actorId: string) => {
    const index = paneIds.indexOf(actorId);
    if (index < 0) return;
    setPage(groupId, Math.floor(index / pageSize));
    focusActor(actorId);
  };
  const otherAttention = actors.filter((actor) => !pageIds.has(actor.id) && needsAttention(actor));
  const controlClass =
    "inline-flex h-8 shrink-0 items-center justify-center rounded-md hover:bg-[var(--glass-tab-bg)] disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-text-secondary)]";
  const buttonClass = `${controlClass} px-2`;
  // Same size as the other header keys; touch screens get the larger target they use.
  const pageButtonClass = `${controlClass} w-8 pointer-coarse:min-h-[44px] pointer-coarse:min-w-[44px] md:pointer-coarse:min-h-10 md:pointer-coarse:min-w-10`;

  const chooseLimit = (next: TerminalPaneLimit) => {
    if (next === paneLimit) return;
    const nextSize = terminalPageLayout(paneIds.length, 0, size.width, size.height, next).pageSize;
    // The terminal last in use stays in view, or else the first one on this page.
    const { groupId: focusedGroupId, actorId: focusedActorId } = lastFocused.current;
    const focused =
      focusedGroupId === groupId && pageIds.has(focusedActorId)
        ? paneIds.indexOf(focusedActorId)
        : -1;
    setTerminalPaneLimit(next);
    setPage(groupId, Math.floor((focused >= 0 ? focused : start) / nextSize));
  };
  const layoutLabel = (limit: TerminalPaneLimit) => t(`workView.layoutLimit${limit}`);
  // Only a work area that hides members counts as reduced; a short Group or last page does not.
  const reducedTo =
    size.width > 0 && size.height > 0 && pageSize < paneLimit && paneIds.length > pageSize
      ? pageSize
      : 0;
  const layoutNote = reducedTo ? t("workView.layoutReduced", { count: reducedTo }) : undefined;
  const shownPanes = Math.min(pageSize, paneIds.length);
  const layoutMenu =
    tiled && paneIds.length > 1 ? (
      <SelectMenu
        value={paneLimit}
        options={TERMINAL_PANE_LIMITS.map((limit) => ({ value: limit, label: layoutLabel(limit) }))}
        onChange={chooseLimit}
        ariaLabel={t("workView.layout")}
        title={[t("workView.layoutTitle", { layout: layoutLabel(paneLimit) }), layoutNote]
          .filter(Boolean)
          .join("\n")}
        note={layoutNote}
        trigger={
          <TerminalLayoutIcon panes={shownPanes > 2 ? 4 : shownPanes === 2 ? 2 : 1} size={17} />
        }
        className={`${pageButtonClass} min-h-0 pointer-fine:min-h-0 bg-transparent px-0`}
        contentClassName="w-max"
        triggerProps={{ "data-lcd-key": "", "data-terminal-layout": "" }}
      />
    ) : null;

  const pager =
    pageCount > 1 && tiled ? (
      <nav className="flex shrink-0 items-center text-xs" aria-label={t("workView.pages")}>
        <button
          type="button"
          className={pageButtonClass}
          data-lcd-key
          disabled={page === 0 || loading}
          onClick={() => setPage(groupId, page - 1)}
          aria-label={t("workView.previous")}
        >
          <ChevronLeftIcon size={18} strokeWidth={1.25} absoluteStrokeWidth={false} />
        </button>
        <span
          aria-live="polite"
          aria-atomic="true"
          className="min-w-8 text-center tabular-nums text-[var(--color-text-secondary)]"
        >
          {page + 1}/{pageCount}
        </span>
        <button
          type="button"
          className={pageButtonClass}
          data-lcd-key
          disabled={page + 1 === pageCount || loading}
          onClick={() => setPage(groupId, page + 1)}
          aria-label={t("workView.next")}
        >
          <ChevronRightIcon size={18} strokeWidth={1.25} absoluteStrokeWidth={false} />
        </button>
        {otherAttention.length > 0 ? (
          <button
            type="button"
            className={`${buttonClass} text-amber-700 dark:text-amber-300`}
            data-terminal-attention
            data-lcd-key
            onClick={() => chooseActor(otherAttention[0].id)}
            aria-label={t("workView.otherAttention", { count: otherAttention.length })}
            title={t("workView.otherAttention", { count: otherAttention.length })}
          >
            !
          </button>
        ) : null}
      </nav>
    ) : null;

  const unread =
    session.chatUnreadCount > 0 ? (
      <span
        className="ml-1 text-xs tabular-nums"
        aria-label={t("workView.unread", { count: session.chatUnreadCount })}
      >
        {session.chatUnreadCount > 99 ? "99+" : session.chatUnreadCount}
      </span>
    ) : null;
  return (
    <div
      ref={root}
      onFocus={(event) => {
        const pane = (event.target as HTMLElement).closest<HTMLElement>("[data-runtime-actor-id]");
        if (pane?.dataset.runtimeGroupId === groupId) {
          lastFocused.current = { groupId, actorId: pane.dataset.runtimeActorId || "" };
        }
      }}
      inert={covered || undefined}
      aria-hidden={covered || undefined}
      className="relative flex min-h-0 min-w-0 flex-1 flex-col"
      data-group-work-area
    >
      {workControlsHost
        ? createPortal(
            <>
              <div
                className="hidden shrink-0 items-center rounded-lg bg-[var(--glass-tab-bg)] p-0.5 @min-[600px]/group-work-header:inline-flex"
                role="group"
                aria-label={t("workView.label")}
                data-group-view-switch
              >
                {(["messages", "terminals"] as const).map((view) => (
                  <button
                    key={view}
                    type="button"
                    aria-pressed={session.workView === view}
                    className={`${buttonClass} text-sm ${session.workView === view ? "bg-[var(--glass-tab-bg-active)] ring-1 ring-inset ring-[var(--glass-tab-border-active)] font-semibold text-[var(--color-text-primary)]" : "text-[var(--color-text-tertiary)]"}`}
                    onClick={() => setView(groupId, view)}
                  >
                    <span>{t(`workView.${view}`)}</span>
                    {view === "messages" ? unread : null}
                  </button>
                ))}
              </div>
              <button
                type="button"
                className={`${buttonClass} @min-[600px]/group-work-header:hidden`}
                data-group-view-toggle
                aria-label={t("workView.switchTo", {
                  view: t(tiled ? "workView.messages" : "workView.terminals"),
                })}
                title={t("workView.switchTo", {
                  view: t(tiled ? "workView.messages" : "workView.terminals"),
                })}
                onClick={() => setView(groupId, tiled ? "messages" : "terminals")}
              >
                {tiled ? <WorkGridIcon size={17} /> : <WorkMessagesIcon size={17} />}
                {unread}
              </button>
              {!isSmallScreen ? layoutMenu : null}
              {!isSmallScreen ? pager : null}
            </>,
            workControlsHost,
          )
        : null}
      {sidePanelControlsHost ? createPortal(sidePanelControls, sidePanelControlsHost) : null}
      <div
        key={groupId}
        className={tiled ? "hidden" : "relative flex min-h-0 flex-1 flex-col"}
        inert={tiled ? true : undefined}
        aria-hidden={tiled ? true : undefined}
        data-group-message-view
      >
        {children}
      </div>
      <div
        className={tiled ? "grid min-h-0 min-w-0 flex-1" : "contents"}
        style={
          tiled
            ? {
                gridTemplateColumns: `repeat(${Math.min(2, Math.max(1, pagePaneIds.length))},minmax(0,1fr))`,
                gridTemplateRows:
                  pagePaneIds.length > 2 ? "repeat(2,minmax(0,1fr))" : "minmax(0,1fr)",
              }
            : undefined
        }
        data-group-terminal-view={tiled ? "visible" : "hidden"}
      >
        {orderedEntries.map((entry) => {
          const { actorId } = entry;
          const currentGroup = entry.groupId === groupId;
          const expanded = currentGroup && activeActorId === actorId;
          const inPage = currentGroup && tiled && pageIds.has(actorId);
          const paneIndex = pagePaneIds.indexOf(actorId);
          const visible = isVisible && !covered && (inPage || expanded);
          return (
            <div
              key={entry.key}
              className={
                inPage
                  ? `group/runtime-pane min-h-0 min-w-0 overflow-hidden border-[var(--glass-border-subtle)] ${paneIndex % 2 === 1 ? "border-l" : ""} ${paneIndex >= 2 ? "border-t" : ""}`
                  : expanded
                    ? "contents"
                    : "hidden"
              }
              tabIndex={-1}
              data-runtime-actor-id={actorId}
              data-runtime-group-id={entry.groupId}
              inert={!visible || undefined}
              aria-hidden={!visible || undefined}
            >
              <RuntimeInspectorModal
                isOpen={visible}
                inline={!expanded}
                isDark={isDark}
                onClose={() => {
                  onInspectActor("chat");
                  if (inPage) focusActor(actorId);
                }}
                titleId={`runtime-inspector-${entry.groupId}-${actorId}`}
                closeAriaLabel={t("workView.restore")}
              >
                <ErrorBoundary>
                  {cloneElement(entry.element, {
                    isVisible: visible,
                    compact: !expanded,
                    isDark,
                    isSmallScreen,
                    readOnly,
                    navigation: inPage && !expanded && isSmallScreen ? pager : undefined,
                    onPage:
                      inPage && !expanded && pageCount > 1 && !loading
                        ? (direction: -1 | 1) =>
                            setPage(groupId, Math.max(0, Math.min(pageCount - 1, page + direction)))
                        : undefined,
                    onExpand: visible ? () => onInspectActor(actorId) : NOOP,
                  })}
                </ErrorBoundary>
              </RuntimeInspectorModal>
            </div>
          );
        })}
        {terminalShown
          ? (() => {
              const expanded = activeActorId === GROUP_TERMINAL_TAB;
              const inPage = tiled && pageIds.has(GROUP_TERMINAL_TAB);
              const paneIndex = pagePaneIds.indexOf(GROUP_TERMINAL_TAB);
              const visible = isVisible && !covered && (inPage || expanded);
              const titleId = `runtime-inspector-${groupId}-group-terminal`;
              return (
                <div
                  key={`group-terminal:${groupId}`}
                  className={
                    inPage
                      ? `group/runtime-pane min-h-0 min-w-0 overflow-hidden border-[var(--glass-border-subtle)] ${paneIndex % 2 === 1 ? "border-l" : ""} ${paneIndex >= 2 ? "border-t" : ""}`
                      : expanded
                        ? "contents"
                        : "hidden"
                  }
                  tabIndex={-1}
                  data-runtime-actor-id={GROUP_TERMINAL_TAB}
                  data-runtime-group-id={groupId}
                  inert={!visible || undefined}
                  aria-hidden={!visible || undefined}
                >
                  <RuntimeInspectorModal
                    isOpen={visible}
                    inline={!expanded}
                    isDark={isDark}
                    onClose={() => {
                      onInspectActor("chat");
                      if (inPage) focusActor(GROUP_TERMINAL_TAB);
                    }}
                    titleId={titleId}
                    closeAriaLabel={t("groupTerminal.restore")}
                  >
                    <ErrorBoundary>
                      <GroupTerminalPane
                        groupId={groupId}
                        titleId={titleId}
                        isVisible={visible}
                        compact={!expanded}
                        navigation={inPage && !expanded && isSmallScreen ? pager : undefined}
                        onExpand={visible ? () => onInspectActor(GROUP_TERMINAL_TAB) : NOOP}
                        members={actors}
                      />
                    </ErrorBoundary>
                  </RuntimeInspectorModal>
                </div>
              );
            })()
          : null}
        {tiled && paneIds.length === 0 ? (
          <div className="flex min-h-0 items-center justify-center p-6 text-center text-sm text-[var(--color-text-tertiary)]">
            {t(loading ? "workView.loading" : "workView.empty")}
          </div>
        ) : null}
      </div>
    </div>
  );
}
