// Actor action helpers extracted from ActorTab-related logic.
import { useCallback, useRef, useState } from "react";
import { useGroupStore, useUIStore, useModalStore, useInboxStore } from "../stores";
import type { ErrorOrigin } from "../stores/useUIStore";
import * as api from "../services/api";
import { resumeLocalSessionAccess } from "../services/api/localSessions";
import type { Actor } from "../types";
import { beginActorAction, endActorAction } from "./actorActionInFlight";
import { resolveActorLifecycleRunning } from "./actorLifecycleAction";
import { useShallow } from "zustand/react/shallow";
import i18n from "../i18n";
import { formatDaemonError } from "../utils/daemonErrorText";
import { isAcpAuthenticationCode } from "../utils/runtimeConfirmationKeys";
import { revealRuntimeConfirmation } from "./runtimeConfirmation";
import { noticeRuntimeSessionReplaced } from "./runtimeSessionReplacedNotice";

function latestActorHasResumeFailure(groupId: string, actorId: string): boolean {
  if (useGroupStore.getState().selectedGroupId !== groupId) return false;
  const aid = String(actorId || "").trim();
  if (!aid) return false;
  const latest = useGroupStore
    .getState()
    .actors.find((item) => String(item.id || "").trim() === aid);
  return (
    String(latest?.runtime_session_status || "")
      .trim()
      .toLowerCase() === "resume_failed"
  );
}

/** A sign-in refusal of Start or Restart stays tied to its member; other errors do not. */
function signInOrigin(groupId: string, actorId: string, code: unknown): ErrorOrigin | undefined {
  return isAcpAuthenticationCode(code) ? { groupId, actorId } : undefined;
}

/**
 * The sign-in error this member's earlier Start or Restart left, if it is still the one shown.
 * The member's next successful Start or Restart closes it only while it stays that same object:
 * an error shown in the meantime, from any member, replaces the object and is kept.
 */
function signInErrorOf(groupId: string, actorId: string): ErrorOrigin | null {
  const origin = useUIStore.getState().errorOrigin;
  return origin && origin.groupId === groupId && origin.actorId === actorId ? origin : null;
}

function closeSignInError(origin: ErrorOrigin | null) {
  if (origin && useUIStore.getState().errorOrigin === origin) useUIStore.getState().dismissError();
}

export function useActorActions(groupId: string) {
  const { refreshActors, refreshGroups, loadGroup, clearStreamingEventsForActor } = useGroupStore(
    useShallow((s) => ({
      refreshActors: s.refreshActors,
      refreshGroups: s.refreshGroups,
      loadGroup: s.loadGroup,
      clearStreamingEventsForActor: s.clearStreamingEventsForActor,
    })),
  );
  const { changeActorBusy, setActiveTab, showError } = useUIStore(
    useShallow((s) => ({
      changeActorBusy: s.changeActorBusy,
      setActiveTab: s.setActiveTab,
      showError: s.showError,
    })),
  );
  const { openModal, openActorEditor: editActor } = useModalStore(
    useShallow((s) => ({ openModal: s.openModal, openActorEditor: s.openActorEditor })),
  );
  const { openInbox, setInboxMessages } = useInboxStore(
    useShallow((s) => ({ openInbox: s.openInbox, setInboxMessages: s.setInboxMessages })),
  );

  // Local state: terminal epoch is used to force a terminal re-mount.
  const [termEpochByActor, setTermEpochByActor] = useState<Record<string, number>>({});
  const actorActionInFlightRef = useRef<Set<string>>(new Set());

  // Start/stop actor
  const toggleActorEnabled = useCallback(
    async (actor: Actor, runningOverride?: boolean) => {
      if (!actor || !groupId) return;
      const isRunning = resolveActorLifecycleRunning(actor, runningOverride);
      const actionKey = JSON.stringify([groupId, actor.id]);
      if (!beginActorAction(actorActionInFlightRef, actionKey)) return;
      const expectedTab = useUIStore.getState().activeTab;
      const starting = !isRunning && !actor.external_session_id;
      const signInError = starting ? signInErrorOf(groupId, actor.id) : null;
      changeActorBusy(groupId, actor.id, 1);
      try {
        const resp = isRunning
          ? await api.stopActor(groupId, actor.id)
          : actor.external_session_id
            ? await resumeLocalSessionAccess(groupId, actor.id, actor.external_session_id)
            : await api.startActor(groupId, actor.id);
        if (!resp.ok) {
          await Promise.all([refreshActors(groupId), refreshGroups()]);
          const awaitingConfirmation = revealRuntimeConfirmation(groupId, actor.id, expectedTab);
          if (
            awaitingConfirmation ||
            isRunning ||
            !latestActorHasResumeFailure(groupId, actor.id)
          ) {
            showError(
              formatDaemonError(resp.error),
              starting ? signInOrigin(groupId, actor.id, resp.error?.code) : undefined,
            );
          }
          return;
        }
        closeSignInError(signInError);
        clearStreamingEventsForActor(actor.id, groupId);
        await Promise.all([refreshActors(groupId), refreshGroups()]);
        if (!isRunning) {
          revealRuntimeConfirmation(groupId, actor.id, expectedTab, resp.result);
          noticeRuntimeSessionReplaced(actor.title || actor.id, resp.result);
        }
      } finally {
        endActorAction(actorActionInFlightRef, actionKey);
        changeActorBusy(groupId, actor.id, -1);
      }
    },
    [
      groupId,
      changeActorBusy,
      showError,
      refreshActors,
      refreshGroups,
      clearStreamingEventsForActor,
    ],
  );

  // Restart actor
  const relaunchActor = useCallback(
    async (actor: Actor) => {
      if (!groupId || !actor) return;
      const actionKey = JSON.stringify([groupId, actor.id]);
      if (!beginActorAction(actorActionInFlightRef, actionKey)) return;
      const expectedTab = useUIStore.getState().activeTab;
      const signInError = signInErrorOf(groupId, actor.id);
      changeActorBusy(groupId, actor.id, 1);
      try {
        const resp = await api.restartActor(groupId, actor.id);
        if (!resp.ok) {
          await Promise.all([refreshActors(groupId), refreshGroups()]);
          const awaitingConfirmation = revealRuntimeConfirmation(groupId, actor.id, expectedTab);
          if (awaitingConfirmation || !latestActorHasResumeFailure(groupId, actor.id)) {
            showError(
              formatDaemonError(resp.error),
              signInOrigin(groupId, actor.id, resp.error?.code),
            );
          }
        } else {
          closeSignInError(signInError);
          await Promise.all([refreshActors(groupId), refreshGroups()]);
          revealRuntimeConfirmation(groupId, actor.id, expectedTab, resp.result);
          noticeRuntimeSessionReplaced(actor.title || actor.id, resp.result);
        }
        setTermEpochByActor((prev) => ({ ...prev, [actionKey]: (prev[actionKey] || 0) + 1 }));
      } finally {
        endActorAction(actorActionInFlightRef, actionKey);
        changeActorBusy(groupId, actor.id, -1);
      }
    },
    [groupId, changeActorBusy, showError, refreshActors, refreshGroups],
  );

  // Start a fresh runtime session with the actor's current settings.
  const startNewActorSession = useCallback(
    async (actor: Actor) => {
      if (!groupId || !actor) return;
      const actionKey = JSON.stringify([groupId, actor.id]);
      if (!beginActorAction(actorActionInFlightRef, actionKey)) return;
      const expectedTab = useUIStore.getState().activeTab;
      changeActorBusy(groupId, actor.id, 1);
      try {
        const resp = await api.newActorSession(groupId, actor.id);
        if (!resp.ok) {
          await Promise.all([refreshActors(groupId), refreshGroups()]);
          revealRuntimeConfirmation(groupId, actor.id, expectedTab);
          showError(formatDaemonError(resp.error));
        } else {
          clearStreamingEventsForActor(actor.id, groupId);
          await Promise.all([refreshActors(groupId), refreshGroups()]);
          revealRuntimeConfirmation(groupId, actor.id, expectedTab, resp.result);
        }
        setTermEpochByActor((prev) => ({ ...prev, [actionKey]: (prev[actionKey] || 0) + 1 }));
      } finally {
        endActorAction(actorActionInFlightRef, actionKey);
        changeActorBusy(groupId, actor.id, -1);
      }
    },
    [
      groupId,
      changeActorBusy,
      showError,
      refreshActors,
      refreshGroups,
      clearStreamingEventsForActor,
    ],
  );

  // Remove actor
  const removeActor = useCallback(
    async (actor: Actor, currentActiveTab: string) => {
      if (!actor || !groupId) return;
      if (
        !window.confirm(
          i18n.t(
            actor.external_session_id
              ? "actors:nativeSession.removeConfirm"
              : "actors:removeAgentConfirm",
            { name: actor.title || actor.id },
          ),
        )
      )
        return;
      changeActorBusy(groupId, actor.id, 1);
      try {
        const resp = await api.removeActor(groupId, actor.id);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        clearStreamingEventsForActor(actor.id, groupId);
        if (
          useGroupStore.getState().selectedGroupId === groupId &&
          currentActiveTab === actor.id &&
          useUIStore.getState().activeTab === actor.id
        ) {
          setActiveTab("chat");
        }
        await Promise.all([refreshActors(groupId), refreshGroups()]);
        if (useGroupStore.getState().selectedGroupId === groupId) await loadGroup(groupId);
      } finally {
        changeActorBusy(groupId, actor.id, -1);
      }
    },
    [
      groupId,
      changeActorBusy,
      showError,
      refreshActors,
      refreshGroups,
      loadGroup,
      setActiveTab,
      clearStreamingEventsForActor,
    ],
  );

  // Open inbox modal
  const openActorInbox = useCallback(
    async (actor: Actor) => {
      if (!actor || !groupId) return;
      const target = { groupId, actorId: actor.id };
      changeActorBusy(groupId, actor.id, 1);
      try {
        openInbox(target);
        openModal("inbox");
        const resp = await api.fetchInbox(groupId, actor.id);
        if (useInboxStore.getState().inboxTarget !== target) return;
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setInboxMessages(target, resp.result.messages || []);
      } finally {
        changeActorBusy(groupId, actor.id, -1);
      }
    },
    [groupId, changeActorBusy, showError, openInbox, setInboxMessages, openModal],
  );

  // Get actor termEpoch
  const getTermEpoch = useCallback(
    (actorId: string) => termEpochByActor[JSON.stringify([groupId, actorId])] || 0,
    [groupId, termEpochByActor],
  );

  return {
    termEpochByActor,
    getTermEpoch,
    toggleActorEnabled,
    relaunchActor,
    startNewActorSession,
    editActor,
    removeActor,
    openActorInbox,
  };
}
