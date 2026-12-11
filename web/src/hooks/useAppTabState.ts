import React, { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { useGroupStore, useUIStore, useModalStore, selectChatBucketState } from "../stores";
import { useTerminalPaneLimit } from "../stores/terminalPaneLimit";
import { requestWorkspaceNavigation } from "../stores/workspaceNavigation";
import { getChatSession, groupMessagesVisible } from "../stores/useUIStore";
import type { Actor } from "../types";
import { useShortTouchViewport } from "./useShortTouchViewport";
import { isLiveChatBottom } from "./chat/chatScrollFocus";
import { useTypeToFocusComposer } from "./chat/useTypeToFocusComposer";
import { isCurrentWorkAreaPosition, type WorkAreaPosition } from "./workAreaPosition";

export function isChatViewportAtBottom(
  scrollHeight: number,
  scrollTop: number,
  clientHeight: number,
  threshold = 100,
): boolean {
  return scrollHeight - scrollTop - clientHeight < threshold;
}

type UseAppTabStateOptions = {
  activeTab: string;
  runtimeActors: Actor[];
  selectedGroupId: string;
  isSmallScreen: boolean;
  setActiveTab: (tab: string) => void;
  setShowScrollButton: (groupId: string, value: boolean) => void;
  setChatUnreadCount: (groupId: string, value: number) => void;
};

export type CreatedNativeActorNavigation = {
  groupId: string;
  actorId: string;
  origin: WorkAreaPosition;
  runtime: "chatgpt_dots" | "grok_web_model";
};

type UseAppTabStateResult = {
  composerRef: React.RefObject<HTMLTextAreaElement | null>;
  fileInputRef: React.RefObject<HTMLInputElement | null>;
  eventContainerRef: React.MutableRefObject<HTMLDivElement | null>;
  contentRef: React.MutableRefObject<HTMLDivElement | null>;
  activeTabRef: React.MutableRefObject<string>;
  chatAtBottomRef: React.MutableRefObject<boolean>;
  actorsRef: React.MutableRefObject<Actor[]>;
  allTabs: string[];
  handleTabChange: (newTab: string) => void;
  onNativeActorCreated: (visit: CreatedNativeActorNavigation) => void;
};

export function useAppTabState({
  activeTab,
  runtimeActors,
  selectedGroupId,
  isSmallScreen,
  setActiveTab,
  setShowScrollButton,
  setChatUnreadCount,
}: UseAppTabStateOptions): UseAppTabStateResult {
  const shortTouchViewport = useShortTouchViewport();
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const eventContainerRef = useRef<HTMLDivElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const activeTabRef = useRef<string>("chat");
  const chatAtBottomRef = useRef<boolean>(true);
  const actorsRef = useRef<Actor[]>([]);

  const messagesVisible = useUIStore((state) => groupMessagesVisible(selectedGroupId, state));
  const { workView, mobileSurface, terminalPage } = useUIStore((state) =>
    getChatSession(selectedGroupId, state.chatSessions),
  );
  const revealNonce = useUIStore((state) => state.terminalRevealNonce);
  const paneLimit = useTerminalPaneLimit();
  useTypeToFocusComposer(selectedGroupId, composerRef);

  // Creation modals unmount before delayed Actor hydration; this app-level owner remains.
  const pending = useRef<CreatedNativeActorNavigation | null>(null);
  const openCreatedNativeActor = React.useCallback(() => {
    const visit = pending.current;
    if (!visit) return;
    const group = useGroupStore.getState();
    if (group.selectedGroupId !== visit.groupId || !isCurrentWorkAreaPosition(visit.origin)) {
      pending.current = null;
      return;
    }
    const actor = group.actors.find((actor) => actor.id === visit.actorId);
    if (!actor) return;
    pending.current = null;
    if (actor.runtime !== visit.runtime) return;
    requestWorkspaceNavigation(() => {
      const currentGroup = useGroupStore.getState();
      if (
        currentGroup.selectedGroupId !== visit.groupId ||
        !isCurrentWorkAreaPosition(visit.origin)
      )
        return;
      const currentActor = currentGroup.actors.find(
        (item) => item.id === visit.actorId && item.runtime === visit.runtime,
      );
      if (!currentActor) return;
      useUIStore.getState().revealTerminal(visit.groupId, visit.actorId);
      if (visit.runtime === "grok_web_model")
        useModalStore.getState().openActorEditor(currentActor, "chatgpt");
    });
  }, []);

  useEffect(() => {
    openCreatedNativeActor();
  }, [
    runtimeActors,
    selectedGroupId,
    workView,
    mobileSurface,
    terminalPage,
    revealNonce,
    paneLimit,
    openCreatedNativeActor,
  ]);

  const onNativeActorCreated = React.useCallback(
    (visit: CreatedNativeActorNavigation) => {
      pending.current = visit;
      openCreatedNativeActor();
    },
    [openCreatedNativeActor],
  );

  const allTabs = useMemo(() => ["chat"], []);

  const handleTabChange = React.useCallback(
    (newTab: string) => {
      setActiveTab(newTab);
    },
    [setActiveTab],
  );

  useEffect(() => {
    activeTabRef.current = activeTab;
    if (!messagesVisible) return;
    if (!selectedGroupId) return;
    const el = eventContainerRef.current;
    if (!el) return;

    const currentWindow = selectChatBucketState(
      useGroupStore.getState(),
      selectedGroupId,
    ).chatWindow;
    const inChatWindow = currentWindow?.groupId === selectedGroupId;
    const atBottom = isLiveChatBottom(
      isChatViewportAtBottom(el.scrollHeight, el.scrollTop, el.clientHeight),
      inChatWindow,
    );
    chatAtBottomRef.current = atBottom;
    setShowScrollButton(selectedGroupId, !atBottom);
    if (atBottom) setChatUnreadCount(selectedGroupId, 0);
  }, [activeTab, messagesVisible, selectedGroupId, setChatUnreadCount, setShowScrollButton]);

  // Arriving at the messages on a wide screen puts the focus in the composer.
  // A viewport change alone, such as turning a phone, moves nobody's focus,
  // and dialogs, search and its return targets keep their focus: closing Chet
  // gives the focus back to its sidebar entry, or to the voice panel opened in
  // its place, which is a dialog but not a modal one.
  const wideScreenRef = useRef(false);
  useLayoutEffect(() => {
    wideScreenRef.current = !isSmallScreen && !shortTouchViewport;
  });
  useEffect(() => {
    if (!messagesVisible || !wideScreenRef.current) return;
    const frame = requestAnimationFrame(() => {
      const keepFocus = document.activeElement?.closest(
        '[role="dialog"], [aria-modal="true"], [data-message-search], [data-message-search-trigger], [data-group-header-menu], [data-chet-dock-entry]',
      );
      if (keepFocus) return;
      composerRef.current?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [activeTab, messagesVisible]);

  useEffect(() => {
    actorsRef.current = runtimeActors;
  }, [runtimeActors]);

  return {
    composerRef,
    fileInputRef,
    eventContainerRef,
    contentRef,
    activeTabRef,
    chatAtBottomRef,
    actorsRef,
    allTabs,
    handleTabChange,
    onNativeActorCreated,
  };
}
