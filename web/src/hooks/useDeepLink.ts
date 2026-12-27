import { requestWorkspaceNavigation, useWorkspaceNavigation } from "../stores/workspaceNavigation";
// useDeepLink - Handle deep links (?group=<id>&event=<event_id>)
// Extracts deep link parsing, application, and openMessageWindow function

import { useRef, useEffect, useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import type { GroupMeta } from "../types";
import { apiJson } from "../services/api/base";
import { refreshGroupsInFlight, type ChatWindowOptions } from "../stores/groupStoreCore";
import { selectMessageUrlGroup } from "../stores/chatMessageNavigation";
import { isTransientApiFailure } from "../utils/transientApiFailure";
import { hasGroupEditor, useModalStore } from "../stores/useModalStore";
import { useUIStore } from "../stores/useUIStore";
import {
  LATE_CLICK_MS,
  onPushTarget,
  type PushMessageTarget,
} from "../features/pushNotifications/navigation";
import {
  beginMessageJumpNavigation,
  cancelMessageJumpTrace,
  startMessageJumpTrace,
  startMessageWindowRequest,
} from "../features/pushNotifications/messageJumpTrace";

type PendingClick = PushMessageTarget & { heldIn?: string; version: number; recheck?: boolean };

interface UseDeepLinkOptions {
  /** List of available groups */
  groups: GroupMeta[];
  /** Whether that list has been loaded, even an empty one. */
  groupsLoaded: boolean;
  /** Populate the list after resolving a notification received during startup. */
  setGroups?: (groups: GroupMeta[]) => void;
  /** Read the latest store state even before React has rendered it. */
  getGroupsSnapshot?: () => GroupMeta[];
  /** Currently selected group ID */
  selectedGroupId: string;
  /** Set selected group ID */
  setSelectedGroupId: (gid: string) => void;
  /** Whether a remote Group, or the list of requests waiting for the user, replaces the local workspace. */
  localWorkspaceHidden?: boolean;
  /** Set active tab */
  setActiveTab: (tab: string) => void;
  /** Open chat window for an event */
  openChatWindow: (
    groupId: string,
    eventId: string,
    options: ChatWindowOptions,
  ) => Promise<boolean>;
  /** Show error message */
  showError: (msg: string) => void;
}

interface UseDeepLinkResult {
  /** A confirmed manual choice, including choosing the already selected Group. */
  selectGroup: (groupId: string) => void;
  /** Open a message in the chat window (handles cross-group navigation) */
  openMessageWindow: (groupId: string, eventId: string) => void;
  /** Parse deep link from URL on mount (call in initial load effect) */
  parseUrlDeepLink: () => void;
}

export function useDeepLink({
  groups,
  groupsLoaded,
  setGroups,
  getGroupsSnapshot,
  selectedGroupId,
  setSelectedGroupId,
  localWorkspaceHidden = false,
  setActiveTab,
  openChatWindow,
  showError,
}: UseDeepLinkOptions): UseDeepLinkResult {
  const { t } = useTranslation("chat");
  const urlParsedRef = useRef(false);
  const deepLinkRef = useRef<{ groupId: string; eventId: string } | null>(null);
  const lookupVersionRef = useRef(0);
  const lookupDeadlineRef = useRef<{ version: number; until: number } | null>(null);
  const messageRequestRef = useRef(0);
  const retryMessageRef = useRef<(groupId: string, eventId: string) => void>(() => {});
  const jumpNoticeRef = useRef<{
    groupId: string | null;
    notice: NonNullable<ReturnType<typeof useUIStore.getState>["notice"]>;
  } | null>(null);
  const groupsRef = useRef(groups);
  groupsRef.current = groups;
  const selectedGroupRef = useRef(selectedGroupId);
  selectedGroupRef.current = selectedGroupId;
  const [click, setPushTarget] = useState<PendingClick | null>(null);
  const editing = useModalStore(hasGroupEditor);
  const leftEditorGroup = click?.heldIn !== undefined && click.heldIn !== selectedGroupId;
  const pushTarget = editing || leftEditorGroup ? null : click;
  const [urlLookupGroup, setUrlLookupGroup] = useState<string | null>(null);
  const pendingNavigation = useWorkspaceNavigation((state) => state.pending);
  const localWorkspaceHiddenRef = useRef(localWorkspaceHidden);

  const clearJumpNotice = useCallback(() => {
    if (jumpNoticeRef.current && useUIStore.getState().notice === jumpNoticeRef.current.notice)
      useUIStore.getState().dismissNotice();
    jumpNoticeRef.current = null;
  }, []);

  const startTrace = useCallback(
    (groupId: string, eventId: string, source: "worker" | "url" | "retry", startedAt?: number) => {
      startMessageJumpTrace(groupId, eventId, source, {
        workerToPageMs:
          startedAt === undefined ? null : Math.max(0, Math.round(Date.now() - startedAt)),
        isCurrentGroup: () => selectedGroupRef.current === groupId,
        isWaitingForUser: () =>
          hasGroupEditor(useModalStore.getState()) || !!useWorkspaceNavigation.getState().pending,
      });
    },
    [],
  );

  useEffect(
    () => () => {
      messageRequestRef.current += 1;
      clearJumpNotice();
      cancelMessageJumpTrace();
    },
    [clearJumpNotice],
  );

  useEffect(() => {
    const owner = jumpNoticeRef.current?.groupId;
    if (owner != null && owner !== selectedGroupId) clearJumpNotice();
  }, [clearJumpNotice, selectedGroupId]);

  const cancelPendingLink = useCallback(
    (stayIn?: string) => {
      lookupVersionRef.current += 1;
      // Staying in this Group ends a pending switch, not a message read
      // already under way here. That read can still offer its own retry.
      if (!stayIn || stayIn !== selectedGroupRef.current) messageRequestRef.current += 1;
      deepLinkRef.current = null;
      setPushTarget(null);
      setUrlLookupGroup(null);
      if (!stayIn || jumpNoticeRef.current?.groupId !== stayIn) clearJumpNotice();
      cancelMessageJumpTrace();
    },
    [clearJumpNotice],
  );

  const selectGroup = useCallback(
    (groupId: string) => {
      cancelPendingLink(groupId);
      setSelectedGroupId(groupId);
    },
    [cancelPendingLink, setSelectedGroupId],
  );

  const openTarget = useCallback(
    (groupId: string, eventId: string) => {
      const request = ++messageRequestRef.current;
      const finishTrace = startMessageWindowRequest(groupId, eventId);
      void (async () => {
        let opened: boolean;
        try {
          opened = await openChatWindow(groupId, eventId, { mode: "go" });
        } catch {
          opened = false;
        }
        finishTrace?.(opened === false ? "failed" : "resolved");
        if (opened !== false || messageRequestRef.current !== request) return;
        if (selectedGroupRef.current !== groupId) return;
        const notice = {
          message: t("notifications.messageUnavailable"),
          actionLabel: t("notifications.retryMessage"),
          onAction: () => retryMessageRef.current(groupId, eventId),
        };
        jumpNoticeRef.current = { groupId, notice };
        useUIStore.getState().showNotice(notice);
      })();
    },
    [openChatWindow, t],
  );

  // Parse URL params on mount
  const parseUrlDeepLink = useCallback(() => {
    lookupVersionRef.current += 1;
    messageRequestRef.current += 1;
    const params = new URLSearchParams(window.location.search);
    const gid = String(params.get("group") || "").trim();
    const eid = String(params.get("event") || "").trim();
    if (gid && eid) startTrace(gid, eid, "url");
    deepLinkRef.current = gid ? { groupId: gid, eventId: eid } : null;
    urlParsedRef.current = true;
    setUrlLookupGroup(gid || null);
  }, [startTrace]);

  const queueClick = useCallback(
    (target: PushMessageTarget, retry = false) => {
      clearJumpNotice();
      startTrace(target.groupId, target.eventId, retry ? "retry" : "worker", target.startedAt);
      messageRequestRef.current += 1;
      deepLinkRef.current = null;
      setUrlLookupGroup(null);
      setPushTarget({
        ...target,
        version: ++lookupVersionRef.current,
        heldIn: hasGroupEditor(useModalStore.getState()) ? selectedGroupRef.current : undefined,
        recheck: retry,
      });
    },
    [clearJumpNotice, startTrace],
  );

  // A notification click is newer than the page's address, including one the page
  // took while it was starting. The address is read first (useAppChrome's startup
  // effect), so this effect must stay ahead of the one that applies the address:
  // that one can switch Groups or request the old message at once, which taking the
  // click afterwards could not undo.
  useEffect(() => onPushTarget(queueClick), [queueClick]);

  // Keep just the latest click while the user finishes editing. Never change
  // the destination of Save or apply an old click after a forced Group change.
  useEffect(() => {
    if (!click || (!editing && !leftEditorGroup)) return;
    const cancel = () => {
      setPushTarget((current) => (current === click ? null : current));
      cancelMessageJumpTrace();
    };
    const remaining = click.deadline + LATE_CLICK_MS - Date.now();
    if (leftEditorGroup || remaining <= 0) {
      cancel();
      return;
    }
    if (click.heldIn === undefined) {
      setPushTarget((current) =>
        current === click ? { ...click, heldIn: selectedGroupId } : current,
      );
      return;
    }
    // Keep cancellation inside the editor even if a copy or save action
    // replaces the page's transient feedback.
    useModalStore.setState({ cancelPendingJump: cancel });
    const timer = window.setTimeout(cancel, remaining);
    return () => {
      window.clearTimeout(timer);
      useModalStore.setState({ cancelPendingJump: null });
    };
  }, [click, editing, leftEditorGroup, selectedGroupId]);

  // Opening a remote Group, or the list of waiting requests, is a newer choice
  // than a link still waiting for its Group, so the link must not take the page
  // back later. Runs before the effect below, which would otherwise leave a
  // remote Group without the confirmation that protects its unsaved files.
  useEffect(() => {
    const opened = localWorkspaceHidden && !localWorkspaceHiddenRef.current;
    localWorkspaceHiddenRef.current = localWorkspaceHidden;
    if (opened) cancelPendingLink();
  }, [localWorkspaceHidden, cancelPendingLink]);

  // Apply deep link after groups are loaded
  useEffect(() => {
    const dl = deepLinkRef.current;
    if (!dl) return;
    if (hasGroupEditor(useModalStore.getState())) {
      // An editor opened while a startup link was still waiting for its Group.
      lookupVersionRef.current += 1;
      deepLinkRef.current = null;
      setUrlLookupGroup(null);
      cancelMessageJumpTrace();
      return;
    }
    const gid = String(dl.groupId || "").trim();
    const eid = String(dl.eventId || "").trim();
    if (!gid) {
      deepLinkRef.current = null;
      return;
    }
    const visibleGroups = getGroupsSnapshot?.() ?? groups;
    const exists = visibleGroups.some((g) => String(g.group_id || "") === gid);
    if (!exists) {
      // A nonempty list can still predate a newly created Group. The shared
      // lookup below checks the current visible list before calling it missing.
      if (!setGroups && visibleGroups.length > 0) {
        showError(t("notifications.groupNotFound", { groupId: gid }));
        deepLinkRef.current = null;
        setUrlLookupGroup(null);
      }
      return;
    }
    if (selectedGroupId !== gid) {
      setSelectedGroupId(gid);
      return;
    }

    if (eid) {
      beginMessageJumpNavigation(gid, eid);
      openTarget(gid, eid);
    } else setActiveTab("chat");
    deepLinkRef.current = null;
    setUrlLookupGroup(null);
  }, [
    getGroupsSnapshot,
    groups,
    openTarget,
    selectedGroupId,
    setActiveTab,
    setGroups,
    setSelectedGroupId,
    showError,
    t,
  ]);

  // Once the incoming link is resolved, refresh should keep this tab's Group.
  useEffect(() => {
    if (!urlParsedRef.current || deepLinkRef.current) return;
    const gid = String(selectedGroupId || "").trim();
    if (!gid || !groups.some((group) => group.group_id === gid)) return;
    selectMessageUrlGroup(gid);
  }, [groups, selectedGroupId]);

  const navigateToMessage = useCallback(
    (gid: string, eid: string) => {
      lookupVersionRef.current += 1;
      messageRequestRef.current += 1;
      clearJumpNotice();
      beginMessageJumpNavigation(gid, eid);
      // On a phone the Group list is a drawer over the chat, which the message must not hide.
      useUIStore.getState().setSidebarOpen(false);
      // If we're already in the target group, jump immediately
      if (selectedGroupRef.current === gid) {
        openTarget(gid, eid);
        deepLinkRef.current = null;
        setUrlLookupGroup(null);
        return;
      }

      // Otherwise, queue a deep link and switch groups; the effect will open the window
      deepLinkRef.current = { groupId: gid, eventId: eid };
      setUrlLookupGroup(gid);
      setSelectedGroupId(gid);
    },
    [clearJumpNotice, openTarget, setSelectedGroupId],
  );

  retryMessageRef.current = (groupId, eventId) => {
    const retry = () => {
      startTrace(groupId, eventId, "retry");
      navigateToMessage(groupId, eventId);
    };
    if (selectedGroupRef.current === groupId) retry();
    else requestWorkspaceNavigation(retry);
  };

  // Open message window function
  const openMessageWindow = useCallback(
    (groupId: string, eventId: string) => {
      const gid = String(groupId || "").trim();
      const eid = String(eventId || "").trim();
      if (!gid || !eid) return;
      const version = lookupVersionRef.current;
      const navigate = () => {
        if (lookupVersionRef.current !== version) return;
        // An older notification must not occupy the lookup for this link.
        setPushTarget(null);
        navigateToMessage(gid, eid);
      };
      if (selectedGroupId === gid) navigate();
      else requestWorkspaceNavigation(navigate);
    },
    [navigateToMessage, selectedGroupId],
  );

  useEffect(() => {
    const groupId = pushTarget?.groupId || urlLookupGroup;
    if (!groupId || !setGroups) return;
    const version = lookupVersionRef.current;
    if (pushTarget && pushTarget.version !== version) return;
    const before = getGroupsSnapshot?.() ?? groupsRef.current;
    if (!pushTarget?.recheck && before.some((group) => group.group_id === groupId)) return;
    // A link waits for the list the page loads anyway: every reload carries
    // the open Group in its address. Only a list already loaded can be
    // missing a Group made since; a notification is checked either way.
    if (!pushTarget && !groupsLoaded) return;
    const controller = new AbortController();
    // A newer list must win even if its React render has not happened yet.
    const changed = () =>
      controller.signal.aborted ||
      lookupVersionRef.current !== version ||
      (getGroupsSnapshot?.() ?? groupsRef.current) !== before;
    const clearTarget = () => {
      if (pushTarget) setPushTarget((current) => (current === pushTarget ? null : current));
      else {
        deepLinkRef.current = null;
        setUrlLookupGroup(null);
      }
    };
    const unavailable = () => {
      if (changed()) return;
      clearTarget();
      if (!pushTarget) {
        showError(t("notifications.groupsUnavailableForLink"));
        return;
      }
      const notice = {
        message: t("notifications.groupsUnavailable"),
        actionLabel: t("notifications.retryMessage"),
        retriesGroupList: true,
        onAction: () => {
          if (lookupVersionRef.current !== version || useUIStore.getState().notice !== notice)
            return;
          queueClick({ groupId, eventId: pushTarget.eventId, deadline: Date.now() }, true);
        },
      };
      jumpNoticeRef.current = { groupId: null, notice };
      useUIStore.getState().showNotice(notice);
    };
    let remaining = 10_000;
    // A list refresh can restart the check, but not a notification's clock.
    if (pushTarget) {
      if (lookupDeadlineRef.current?.version !== version)
        lookupDeadlineRef.current = { version, until: Date.now() + remaining };
      remaining = lookupDeadlineRef.current.until - Date.now();
    }
    if (remaining <= 0) {
      unavailable();
      return;
    }
    const deadline = window.setTimeout(() => {
      unavailable();
      controller.abort();
    }, remaining);
    void (async () => {
      try {
        const response = await apiJson<{ groups: GroupMeta[] }>("/api/v1/groups", {
          cache: "no-store",
          signal: controller.signal,
        }).catch(() => null);
        if (changed()) return;
        if (!response?.ok || !Array.isArray(response.result?.groups)) {
          // The workbench may still be loading a usable list. Let it publish
          // the result itself; never apply a second copy or prolong the wait.
          if (
            pushTarget &&
            (!response || (!response.ok && isTransientApiFailure(response.error)))
          ) {
            await refreshGroupsInFlight?.catch(() => undefined);
          }
          unavailable();
          return;
        }
        if (!response.result.groups.some((group) => group.group_id === groupId)) {
          showError(t("notifications.groupNotFound", { groupId }));
          clearTarget();
          return;
        }
        setGroups(response.result.groups);
        if (pushTarget?.recheck) {
          setPushTarget((current) =>
            current === pushTarget ? { ...current, recheck: false } : current,
          );
        }
      } finally {
        window.clearTimeout(deadline);
      }
    })();
    return () => {
      window.clearTimeout(deadline);
      controller.abort();
    };
  }, [
    groups,
    groupsLoaded,
    pushTarget,
    urlLookupGroup,
    setGroups,
    getGroupsSnapshot,
    queueClick,
    showError,
    t,
  ]);

  useEffect(() => {
    if (!pushTarget || pushTarget.recheck || groups.length === 0 || pendingNavigation) return;
    if (pushTarget.version !== lookupVersionRef.current) return;
    if (useWorkspaceNavigation.getState().pending) return;
    if (hasGroupEditor(useModalStore.getState())) return;
    if (pushTarget.heldIn !== undefined && Date.now() > pushTarget.deadline + LATE_CLICK_MS) {
      setPushTarget((current) => (current === pushTarget ? null : current));
      cancelMessageJumpTrace();
      return;
    }
    const groupExists = () =>
      (getGroupsSnapshot?.() ?? groupsRef.current).some(
        (group) => group.group_id === pushTarget.groupId,
      );
    if (!groupExists()) {
      if (!setGroups) {
        showError(t("notifications.groupNotFound", { groupId: pushTarget.groupId }));
        setPushTarget((current) => (current === pushTarget ? null : current));
      }
      return;
    }
    const version = lookupVersionRef.current;
    requestWorkspaceNavigation(() => {
      if (lookupVersionRef.current !== version) return;
      if (hasGroupEditor(useModalStore.getState())) {
        setPushTarget(pushTarget);
        return;
      }
      // Group access can change while the discard dialog is open.
      if (!groupExists()) {
        showError(t("notifications.groupNotFound", { groupId: pushTarget.groupId }));
        return;
      }
      navigateToMessage(pushTarget.groupId, pushTarget.eventId);
    });
    // Another click may already be queued between rendering this target
    // and running its effect. Only consume the target we handled.
    setPushTarget((current) => (current === pushTarget ? null : current));
  }, [
    getGroupsSnapshot,
    groups,
    navigateToMessage,
    pendingNavigation,
    pushTarget,
    setGroups,
    showError,
    t,
  ]);

  return { openMessageWindow, parseUrlDeepLink, selectGroup };
}
