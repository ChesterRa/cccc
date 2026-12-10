import {
  cloneElement,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import type { Actor } from "../../types";
import { useUIStore } from "../../stores";
import { getChatSession } from "../../stores/useUIStore";
import { ErrorBoundary } from "../../components/ErrorBoundary";
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  TerminalLayoutIcon,
  WorkGridIcon,
  WorkMessagesIcon,
} from "../../components/Icons";
import { SelectMenu } from "../../components/ui/select-menu";
import { framedTouchIconKey, framedTouchTextKey } from "../../components/ui/toolbarKey";
import {
  setTerminalPaneLimit,
  TERMINAL_PANE_LIMITS,
  useTerminalPaneLimit,
  useTerminalRestoreLimit,
  type TerminalPaneLimit,
} from "../../stores/terminalPaneLimit";
import { terminalCapacity, terminalPageLayout } from "./groupWorkLayout";
import {
  useRetainedRuntimeActors,
  type RuntimeActorRenderer,
  type RuntimeActorView,
} from "./useRetainedRuntimeActors";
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
// How long a revealed pane keeps its frame.
const REVEAL_FRAME_MS = 1200;
// Focus inside these stays where it is when a reveal arrives: someone typing, in a terminal
// or a text field, or working in an open window or menu. The pane is still framed.
const FOCUS_KEEPERS =
  'input, textarea, select, [contenteditable="true"], [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], [aria-modal="true"]';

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

/** Whether the message composer under the work area is the collapsed row (ChatTab relays it). */
export type ComposerCompactState = { groupId: string; compact: boolean };

type LayoutAnchor = { groupId: string; width: number; height: number };
type LayoutKeys = Pick<RuntimeActorView, "onMaximize" | "onRestoreLayout" | "restoreLayout">;

// A pane at least this big shows the full agent content (state, labelled actions, Web Model
// details); smaller panes keep the compact title bar. Measured on the box the grid gives it.
const FULL_PANE_MIN_WIDTH = 900;
const FULL_PANE_MIN_HEIGHT = 600;

/** The height the page layout uses: the kept one while an anchor holds for this Group and width. */
function anchoredHeight(kept: LayoutAnchor | null, groupId: string, width: number, height: number) {
  return kept && kept.groupId === groupId && kept.width === width
    ? Math.max(height, kept.height)
    : height;
}

type Props = {
  groupId: string;
  actors: Actor[];
  availableGroupIds: string[];
  readOnly?: boolean;
  isDark: boolean;
  isVisible: boolean;
  covered?: boolean;
  loading: boolean;
  workControlsHost: HTMLElement | null;
  sidePanelControlsHost: HTMLElement | null;
  isSmallScreen: boolean;
  sidePanelControls?: ReactNode;
  renderActor: RuntimeActorRenderer;
  /** Read during measurement: an expanded composer keeps the terminal layout it found. */
  composerState?: RefObject<ComposerCompactState>;
  children: ReactNode;
};

// A pane's content box; it empties while the pane is not on screen.
const PANE_BODY = "relative flex h-full min-h-0 min-w-0 flex-col overflow-hidden";

function paneClass(index: number) {
  return `group/runtime-pane min-h-0 min-w-0 overflow-hidden border-[var(--glass-border-subtle)] ${index % 2 === 1 ? "border-l" : ""} ${index >= 2 ? "border-t" : ""}`;
}

/** The frame a pane shows for a moment when a member key brings it into view. Keyed by the
 * reveal, so a second reveal of the same pane starts it again. */
function RevealFrame() {
  return (
    <span
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 z-20"
      data-terminal-reveal
    />
  );
}

export function GroupWorkArea({
  groupId,
  actors,
  availableGroupIds,
  readOnly = false,
  isDark,
  isVisible,
  covered = false,
  loading,
  workControlsHost,
  sidePanelControlsHost,
  isSmallScreen,
  sidePanelControls,
  renderActor,
  composerState,
  children,
}: Props) {
  const { t } = useTranslation("chat");
  const session = useUIStore((state) => getChatSession(groupId, state.chatSessions));
  const setView = useUIStore((state) => state.setGroupWorkView);
  const setPage = useUIStore((state) => state.setGroupTerminalPage);
  const reveal = useUIStore((state) => state.terminalReveal);
  const revealTerminal = useUIStore((state) => state.revealTerminal);
  const clearReveal = useUIStore((state) => state.clearTerminalReveal);
  const root = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const tiled = session.workView === "terminals";
  const paneLimit = useTerminalPaneLimit();
  const restoreLimit = useTerminalRestoreLimit();
  // The Group terminal is not a member: it joins the grid after them while it runs, or once
  // its key asked for it, so its panel can start the shell; that panel can be put away.
  const terminalAvailable = useGroupTerminalAvailable() && !readOnly;
  const terminalRunning = useGroupTerminal(groupId).running;
  const [requestedTerminals, setRequestedTerminals] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const terminalRequested = requestedTerminals.has(groupId);
  const terminalInGrid = terminalAvailable && (terminalRunning || terminalRequested);
  const forgetTerminalRequest = useCallback(
    (id: string) =>
      setRequestedTerminals((current) => {
        if (!current.has(id)) return current;
        const next = new Set(current);
        next.delete(id);
        return next;
      }),
    [],
  );
  // A shell that stops after it ran takes its pane with it.
  const runningSeen = useRef({ groupId, running: terminalRunning });
  useEffect(() => {
    const seen = runningSeen.current;
    if (seen.groupId === groupId && seen.running && !terminalRunning)
      forgetTerminalRequest(groupId);
    runningSeen.current = { groupId, running: terminalRunning };
  }, [groupId, terminalRunning, forgetTerminalRequest]);
  // The pane a member key brought into view, framed for a moment.
  const [revealed, setRevealed] = useState<{
    groupId: string;
    actorId: string;
    nonce: number;
  } | null>(null);
  useEffect(() => {
    if (!revealed) return;
    const timer = window.setTimeout(
      () => setRevealed((current) => (current?.nonce === revealed.nonce ? null : current)),
      REVEAL_FRAME_MS,
    );
    return () => window.clearTimeout(timer);
  }, [revealed]);
  const paneIds = useMemo(
    () => [...actors.map((actor) => actor.id), ...(terminalInGrid ? [GROUP_TERMINAL_TAB] : [])],
    [actors, terminalInGrid],
  );
  // While the message composer is expanded, the layout keeps the height it had before, so
  // the same panes stay on the same page and each pane shrinks instead of being re-paged.
  // A width change, leaving the terminal view or another Group clears it.
  const anchor = useRef<LayoutAnchor | null>(null);
  const lastOuterHeight = useRef(0);
  // The composer state seen at the last measurement: an anchor is taken only on its own
  // collapsed-to-expanded change in this Group, never from another Group's or view's height.
  const lastComposer = useRef<ComposerCompactState | null>(null);
  const { page, pageCount, pageSize, start } = terminalPageLayout(
    paneIds.length,
    session.terminalPage,
    size.width,
    anchoredHeight(anchor.current, groupId, size.width, size.height),
    paneLimit,
  );
  // Do not attach PTYs to a provisional grid before its available size is known.
  const sized = size.width > 0 && size.height > 0;
  const pagePaneIds = sized ? paneIds.slice(start, start + pageSize) : [];
  const pageIds = new Set(pagePaneIds);
  // The panes on screen: the grid's page in the terminal view.
  const shownPaneIds = sized && tiled ? pagePaneIds : [];
  // Whether this work area could show more than one pane: below that, the layout keys go.
  const capacity = terminalCapacity(
    size.width,
    anchoredHeight(anchor.current, groupId, size.width, size.height),
  );
  const entries = useRetainedRuntimeActors({
    groupId,
    actors,
    loading,
    readOnly,
    renderActor,
    availableGroupIds,
    visibleActorIds:
      isVisible && !covered ? shownPaneIds.filter((id) => id !== GROUP_TERMINAL_TAB) : [],
  });
  // Retention order changes when Web Models unmount; placement follows the Group.
  const actorOrder = new Map(actors.map((actor, index) => [actor.id, index]));
  const entryPosition = (entry: (typeof entries)[number]) =>
    entry.groupId === groupId ? (actorOrder.get(entry.actorId) ?? actors.length) : actors.length;
  const orderedEntries = [...entries].sort(
    (left, right) => entryPosition(left) - entryPosition(right),
  );

  const layoutRef = useRef({ paneIds, pageSize, start, loading, paneLimit, tiled, size });
  const measured = useRef(false);
  // Opening the layout menu moves focus into it, so remember the pane that had it last.
  // The area is reused across Groups, and Actor IDs repeat between Groups.
  const lastFocused = useRef({ groupId: "", actorId: "" });
  // Updated before the browser lays out and reports a resize, so the observer below never
  // sees the layout of the render before.
  useLayoutEffect(() => {
    layoutRef.current = { paneIds, pageSize, start, loading, paneLimit, tiled, size };
  }, [paneIds, pageSize, start, loading, paneLimit, tiled, size]);
  useEffect(() => {
    anchor.current = null;
  }, [groupId, tiled]);

  useEffect(() => {
    const element = root.current;
    if (!element) return;
    const update = () => {
      const nextWidth = element.clientWidth;
      const nextHeight = element.clientHeight;
      if (nextWidth <= 0 || nextHeight <= 0) return;
      const previous = layoutRef.current;
      const composer = composerState?.current;
      const expanded = composer?.groupId === groupId && composer.compact === false;
      const seen = lastComposer.current;
      const justExpanded = expanded && seen?.groupId === groupId && seen.compact === true;
      lastComposer.current = composer ? { ...composer } : null;
      // The chat column holds both the work area and the composer: if it kept its height
      // while the work area shrank, the composer took the space; otherwise the window resized.
      const outerHeight = element.closest<HTMLElement>("[data-chat-column]")?.clientHeight ?? 0;
      const outerChanged = outerHeight !== lastOuterHeight.current;
      lastOuterHeight.current = outerHeight;
      const kept = anchor.current;
      if (!expanded || !previous.tiled || outerChanged || (kept && kept.width !== nextWidth)) {
        anchor.current = null;
      } else if (
        !kept &&
        justExpanded &&
        measured.current &&
        previous.size.width === nextWidth &&
        nextHeight < previous.size.height
      ) {
        // The composer just took this height: keep the layout measured before it.
        anchor.current = { groupId, width: nextWidth, height: previous.size.height };
      }
      const nextSize = terminalPageLayout(
        previous.paneIds.length,
        0,
        nextWidth,
        anchoredHeight(anchor.current, groupId, nextWidth, nextHeight),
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
  }, [composerState, groupId, setPage]);

  // `keyboard: false` focuses the pane itself, so a phone's soft keyboard stays down until
  // the user taps into the terminal. Someone typing elsewhere keeps the focus: a reveal that
  // arrives late, such as after a confirmation, only turns the page and frames the pane.
  // The focus waits a frame for the page to show the pane; by then a later reveal may have
  // replaced this one, and the pane must still be on screen.
  const focusActor = useCallback(
    (actorId: string, nonce: number, { keyboard = true }: { keyboard?: boolean } = {}) => {
      requestAnimationFrame(() => {
        if (useUIStore.getState().terminalRevealNonce !== nonce) return;
        // A focus left in a pane the page just hid is nobody's typing.
        const active = document.activeElement;
        if (
          active instanceof HTMLElement &&
          active.closest(FOCUS_KEEPERS) &&
          !active.closest("[inert], [hidden], .hidden")
        )
          return;
        const pane = root.current?.querySelector<HTMLElement>(
          `[data-runtime-group-id="${CSS.escape(groupId)}"][data-runtime-actor-id="${CSS.escape(actorId)}"]`,
        );
        if (!pane || pane.closest("[inert]") || pane.classList.contains("hidden")) return;
        (
          (keyboard ? pane.querySelector<HTMLElement>(".xterm-helper-textarea") : null) || pane
        ).focus();
      });
    },
    [groupId],
  );
  // A reveal from any member key or opener: placed once this Group's grid has a size, before
  // the browser paints the page it leaves. A request for another Group waits for that Group;
  // switching to a third one drops it. A pane still loading waits; a member that is gone is
  // dropped, the view switch aside.
  const revealedGroup = useRef(groupId);
  useLayoutEffect(() => {
    if (revealedGroup.current !== groupId) {
      revealedGroup.current = groupId;
      if (reveal && reveal.groupId !== groupId) {
        clearReveal(reveal.nonce);
        return;
      }
    }
    if (!reveal || reveal.groupId !== groupId || !sized) return;
    // The page follows the space the terminal view really has: switching from the messages can
    // change it (the member bar joins), and the observer reports that before placing.
    const element = root.current;
    if (!element || element.clientWidth !== size.width || element.clientHeight !== size.height) {
      return;
    }
    if (reveal.actorId === GROUP_TERMINAL_TAB && terminalAvailable && !terminalInGrid) {
      setRequestedTerminals((current) => new Set(current).add(groupId));
      return;
    }
    const index = paneIds.indexOf(reveal.actorId);
    if (index < 0 && loading) return;
    clearReveal(reveal.nonce);
    if (index < 0) return;
    setPage(groupId, Math.floor(index / pageSize));
    setRevealed({ groupId, actorId: reveal.actorId, nonce: reveal.nonce });
    focusActor(reveal.actorId, reveal.nonce, { keyboard: !isSmallScreen });
  }, [
    reveal,
    groupId,
    sized,
    size.width,
    size.height,
    loading,
    paneIds,
    pageSize,
    terminalAvailable,
    terminalInGrid,
    clearReveal,
    setPage,
    focusActor,
    isSmallScreen,
  ]);
  // One way to change the layout for the menu and the panes' own keys: 「一屏 1 个」 on a member
  // is the menu's choice with that member kept in view, and its restore key the menu's choice
  // of the layout it replaced.
  const applyLimit = (next: TerminalPaneLimit, keepActorId: string | null) => {
    const nextSize = terminalPageLayout(
      paneIds.length,
      0,
      size.width,
      anchoredHeight(anchor.current, groupId, size.width, size.height),
      next,
    ).pageSize;
    const index = keepActorId ? paneIds.indexOf(keepActorId) : -1;
    setTerminalPaneLimit(next);
    setPage(groupId, Math.floor((index >= 0 ? index : start) / nextSize));
  };
  // A pane offers 「一屏 1 个」 while its page shows others beside it, and the way back while the
  // layout is 1; neither where the work area only fits one pane, as on a phone.
  const layoutKeys = (actorId: string, shown: boolean): LayoutKeys => {
    const offered = shown && capacity > 1 && paneIds.length > 1;
    if (offered && paneLimit === 1) {
      return {
        onMaximize: undefined,
        onRestoreLayout: () => applyLimit(restoreLimit, actorId),
        restoreLayout: restoreLimit,
      };
    }
    return {
      onMaximize: offered && shownPaneIds.length > 1 ? () => applyLimit(1, actorId) : undefined,
      onRestoreLayout: undefined,
      restoreLayout: undefined,
    };
  };
  // Content density follows the real box each pane gets; the composer's anchor only keeps
  // the same panes on the page, so a pane squeezed by an open composer turns compact.
  const gridColumns = Math.min(2, Math.max(1, shownPaneIds.length));
  const gridRows = shownPaneIds.length > 2 ? 2 : 1;
  const roomyPanes =
    size.width / gridColumns >= FULL_PANE_MIN_WIDTH &&
    size.height / gridRows >= FULL_PANE_MIN_HEIGHT;
  const otherAttention = actors.filter((actor) => !pageIds.has(actor.id) && needsAttention(actor));
  const controlClass =
    "inline-flex h-8 shrink-0 items-center justify-center rounded-md hover:bg-[var(--glass-tab-bg)] disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-text-secondary)]";
  const buttonClass = `${controlClass} px-2 ${framedTouchTextKey}`;
  // Same size as the other header keys, including their touch-screen frame and pad.
  const pageButtonClass = `${controlClass} w-8 ${framedTouchIconKey}`;

  const chooseLimit = (next: TerminalPaneLimit) => {
    if (next === paneLimit) return;
    // The terminal last in use stays in view, or else the first one on this page.
    const { groupId: focusedGroupId, actorId: focusedActorId } = lastFocused.current;
    applyLimit(
      next,
      focusedGroupId === groupId && pageIds.has(focusedActorId) ? focusedActorId : null,
    );
  };
  const layoutLabel = (limit: TerminalPaneLimit) => t(`workView.layoutLimit${limit}`);
  // Only a work area that hides members counts as reduced; a short Group or last page does not.
  const reducedTo =
    size.width > 0 && size.height > 0 && pageSize < paneLimit && paneIds.length > pageSize
      ? pageSize
      : 0;
  const layoutNote = reducedTo ? t("workView.layoutReduced", { count: reducedTo }) : undefined;
  const shownPanes = Math.min(pageSize, paneIds.length);
  // Like the panes' own size keys: offered only where a limit can change the page.
  const layoutMenu =
    tiled && capacity > 1 && paneIds.length > 1 ? (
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
            onClick={() => revealTerminal(groupId, otherAttention[0].id)}
            aria-label={t("workView.otherAttention", { count: otherAttention.length })}
            title={t("workView.otherAttention", { count: otherAttention.length })}
          >
            !
          </button>
        ) : null}
      </nav>
    ) : null;
  // A sideways swipe on a shown pane's title bar, agent or Group terminal alike.
  const pageBy =
    pageCount > 1 && !loading
      ? (direction: -1 | 1) =>
          setPage(groupId, Math.max(0, Math.min(pageCount - 1, page + direction)))
      : undefined;

  const shownView = tiled ? "terminals" : "messages";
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
                    aria-pressed={shownView === view}
                    className={`${buttonClass} text-sm ${shownView === view ? "bg-[var(--glass-tab-bg-active)] ring-1 ring-inset ring-[var(--glass-tab-border-active)] font-semibold text-[var(--color-text-primary)]" : "text-[var(--color-text-tertiary)]"}`}
                    // The lit view stays as it is.
                    onClick={() => {
                      if (view !== shownView) setView(groupId, view);
                    }}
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
                gridTemplateColumns: `repeat(${gridColumns},minmax(0,1fr))`,
                gridTemplateRows: gridRows > 1 ? "repeat(2,minmax(0,1fr))" : "minmax(0,1fr)",
              }
            : undefined
        }
        data-group-terminal-view={tiled ? "visible" : "hidden"}
      >
        {orderedEntries.map((entry) => {
          const { actorId } = entry;
          const currentGroup = entry.groupId === groupId;
          const shown = currentGroup && tiled && pageIds.has(actorId);
          const visible = isVisible && !covered && shown;
          const framed =
            currentGroup && revealed?.groupId === groupId && revealed.actorId === actorId;
          return (
            <div
              key={entry.key}
              className={shown ? paneClass(shownPaneIds.indexOf(actorId)) : "hidden"}
              tabIndex={-1}
              data-runtime-actor-id={actorId}
              data-runtime-group-id={entry.groupId}
              inert={!visible || undefined}
              aria-hidden={!visible || undefined}
            >
              <div className={`${PANE_BODY} ${visible ? "" : "hidden"}`}>
                <ErrorBoundary>
                  {cloneElement(entry.element, {
                    isVisible: visible,
                    density: shown && roomyPanes ? "full" : "compact",
                    isDark,
                    isSmallScreen,
                    readOnly,
                    navigation: shown && isSmallScreen ? pager : undefined,
                    onPage: shown ? pageBy : undefined,
                    ...layoutKeys(actorId, shown),
                  })}
                </ErrorBoundary>
                {framed && visible ? <RevealFrame key={revealed.nonce} /> : null}
              </div>
            </div>
          );
        })}
        {terminalInGrid
          ? (() => {
              const shown = tiled && pageIds.has(GROUP_TERMINAL_TAB);
              const visible = isVisible && !covered && shown;
              const framed =
                revealed?.groupId === groupId && revealed.actorId === GROUP_TERMINAL_TAB;
              const keys = layoutKeys(GROUP_TERMINAL_TAB, shown);
              const titleId = `runtime-inspector-${groupId}-group-terminal`;
              return (
                <div
                  key={`group-terminal:${groupId}`}
                  className={shown ? paneClass(shownPaneIds.indexOf(GROUP_TERMINAL_TAB)) : "hidden"}
                  tabIndex={-1}
                  data-runtime-actor-id={GROUP_TERMINAL_TAB}
                  data-runtime-group-id={groupId}
                  inert={!visible || undefined}
                  aria-hidden={!visible || undefined}
                >
                  <div className={`${PANE_BODY} ${visible ? "" : "hidden"}`}>
                    <ErrorBoundary>
                      <GroupTerminalPane
                        groupId={groupId}
                        titleId={titleId}
                        isVisible={visible}
                        density={shown && roomyPanes ? "full" : "compact"}
                        navigation={shown && isSmallScreen ? pager : undefined}
                        onPage={shown ? pageBy : undefined}
                        onMaximize={keys.onMaximize}
                        onRestoreLayout={keys.onRestoreLayout}
                        restoreLayout={keys.restoreLayout}
                        onDismissPane={
                          terminalRequested && !terminalRunning
                            ? () => forgetTerminalRequest(groupId)
                            : undefined
                        }
                        members={actors}
                        keyboardFocus={!isSmallScreen}
                      />
                    </ErrorBoundary>
                    {framed && visible ? <RevealFrame key={revealed.nonce} /> : null}
                  </div>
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
